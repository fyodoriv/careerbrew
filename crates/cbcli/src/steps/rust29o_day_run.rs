//! `day run` natively (rust-29o): the text form and `--json` (`cmd_day_run`
//! over `workday/plan.build`), with `start_of_day` (`start.view`), the
//! mode (`mode.current`), the wrap-up, the PM promises, the session
//! contract and the dashboard rows, in Python's key order.
//!
//! It is a child of the plain `day start` module (`rust28b_day.rs`), so it
//! reuses that module's preflight rows (shell, MCP, work command, goal and
//! cron), its checkout reader and its refusals. It serves the day start
//! home `rust15::plan_with` accepts (plain or sealed, with or without a
//! saved start record) for an agent (business text hidden) and for the
//! owner's terminal, which also gets the row texts and the unredacted
//! `--json`. It refuses (exit 64) before any write but the folders and locks
//! `plan.build` makes too:
//! - a plugin's step, a step name with a backslash (a label is a `re.sub`
//!   replacement), a probe `shlex` may split differently, a checkout path
//!   pathlib would normalize;
//! - a project whose promise came from a PM update, a machine record that
//!   is not a mapping or whose role is not text;
//! - a `CAREERBREW_WORK_ARGS` that is not valid UTF-8;
//! - a saved start record with a float or a number past 64 bits;
//! - for a live preflight (no saved one): the forms the day start refuses.
use super::rest;
use super::{
    cron_row, env_text, expand, machine_ok, mcp_rows, plugin_labels, py_name, py_space, shell_rows,
    truthy, workflow_rows, J,
};
use crate::args::Parsed;
use crate::steps::rust15::{
    local_path, plan_locks, plan_locks_ready, plan_result, plugin_steps, step_source, Opts,
};
use crate::steps::rust28b::start::{commit, primary_agents, shown, toplevel_in, CheckoutLookup};
use crate::steps::Ctx;
use crate::Outcome;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// One JSON value in Python's insertion order, with `null` and owned keys.
#[derive(Clone)]
enum O {
    N,
    S(String),
    B(bool),
    I(i64),
    /// A float, already in Python's spelling.
    F(String),
    L(Vec<O>),
    M(Vec<(String, O)>),
}

fn st(text: impl Into<String>) -> O {
    O::S(text.into())
}

fn strs(items: &[String]) -> O {
    O::L(items.iter().map(|n| st(n.clone())).collect())
}

fn obj(pairs: Vec<(&str, O)>) -> O {
    O::M(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

/// `json.dumps(value)`: `", "` and `": "` separators, ASCII escapes.
fn dump(value: &O, out: &mut String) {
    match value {
        O::N => out.push_str("null"),
        O::S(text) => crate::render::py_string(text, out),
        O::B(b) => out.push_str(if *b { "true" } else { "false" }),
        O::I(n) => out.push_str(&n.to_string()),
        O::F(text) => out.push_str(text),
        O::L(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                dump(item, out);
            }
            out.push(']');
        }
        O::M(pairs) => {
            out.push('{');
            for (i, (key, item)) in pairs.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                crate::render::py_string(key, out);
                out.push_str(": ");
                dump(item, out);
            }
            out.push('}');
        }
    }
}

fn from_j(value: &J) -> O {
    match value {
        J::S(text) => O::S(text.clone()),
        J::B(b) => O::B(*b),
        J::I(n) => O::I(*n),
        J::L(items) => O::L(items.iter().map(from_j).collect()),
        J::M(pairs) => O::M(
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), from_j(v)))
                .collect(),
        ),
    }
}

fn from_canon(value: &careerbrew_vault::canon::Canon) -> Option<O> {
    use careerbrew_vault::canon::Canon;
    Some(match value {
        Canon::Null => O::N,
        Canon::Bool(b) => O::B(*b),
        Canon::Int(n) => O::I(n.to_string().parse().ok()?),
        Canon::Float(f) => O::F(careerbrew_projects::python_float(*f)),
        Canon::Str(text) => O::S(text.clone()),
        Canon::List(items) => O::L(items.iter().map(from_canon).collect::<Option<_>>()?),
        Canon::Map(pairs) => O::M(
            pairs
                .iter()
                .map(|(k, v)| match k {
                    Canon::Str(k) => Some((k.clone(), from_canon(v)?)),
                    _ => None,
                })
                .collect::<Option<_>>()?,
        ),
        _ => return None,
    })
}

pub(crate) fn ended_json(
    end: &careerbrew_vault::canon::Canon,
    running: &[Value],
    hidden: bool,
    steps: &[Value],
    unsaved: &[String],
) -> Option<String> {
    let O::M(saved) = from_canon(end)? else {
        return None;
    };
    let mut body = saved.clone();
    body.retain(|(key, _)| !["pm", "loops"].contains(&key.as_str()));
    let find = |name: &str| {
        saved
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    };
    body.push(("already".into(), O::B(true)));
    if find("handoff").is_none() {
        body.push((
            "handoff".into(),
            obj(vec![
                ("prs", O::I(0)),
                ("questions", O::I(0)),
                ("other", O::I(0)),
            ]),
        ));
    }
    body.push(("dashboard".into(), st("careerbrew open --view dashboard")));
    let mut pm = match find("pm") {
        Some(O::M(items)) => items.clone(),
        None => Vec::new(),
        _ => return None,
    };
    pm.retain(|(key, _)| !["subject", "body"].contains(&key.as_str()));
    body.push(("pm".into(), O::M(pm)));
    body.push(("loops".into(), end_loops(&[], running, hidden, steps)?));
    if !unsaved.is_empty() {
        let ids = unsaved.iter().map(st).collect();
        body.push(("handoff_missing".into(), O::L(ids)));
    }
    let mut out = String::new();
    dump(&O::M(body), &mut out);
    out.push('\n');
    Some(out)
}

pub(crate) fn end_loop_labels(
    running: &[Value],
    hidden: bool,
    steps: &[Value],
) -> Map<String, Value> {
    let names: Vec<_> = running
        .iter()
        .filter_map(|row| row["step"].as_str())
        .filter(|step| !step.is_empty())
        .map(str::to_owned)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if hidden {
        careerbrew_workexec::timing::labels(steps, &names)
    } else {
        Map::new()
    }
}

fn end_loops(stopped: &[Value], running: &[Value], hidden: bool, steps: &[Value]) -> Option<O> {
    let labels = end_loop_labels(running, hidden, steps);
    let running = running
        .iter()
        .map(|row| {
            let step = row["step"].as_str()?;
            Some(obj(vec![
                ("kind", st(row["kind"].as_str()?)),
                ("id", st(row["id"].as_str()?)),
                (
                    "step",
                    st(labels.get(step).and_then(Value::as_str).unwrap_or(step)),
                ),
            ]))
        })
        .collect::<Option<Vec<_>>>()?;
    let stopped = stopped
        .iter()
        .map(|row| row["id"].as_str().map(st))
        .collect::<Option<Vec<_>>>()?;
    Some(obj(vec![
        ("stopped", O::L(stopped)),
        ("running", O::L(running)),
    ]))
}

pub(crate) fn end_loops_json(
    stopped: &[Value],
    running: &[Value],
    hidden: bool,
    steps: &[Value],
) -> Option<String> {
    let mut out = String::new();
    dump(&end_loops(stopped, running, hidden, steps)?, &mut out);
    Some(out)
}

/// A value read from a data file. Python writes every data file with
/// `sort_keys=True`, so the sorted map order here is the order it reads.
/// None refuses a float or an integer past 64 bits.
fn from_value(value: &Value) -> Option<O> {
    Some(match value {
        Value::Null => O::N,
        Value::Bool(b) => O::B(*b),
        Value::Number(n) => O::I(n.as_i64()?),
        Value::String(text) => O::S(text.clone()),
        Value::Array(items) => O::L(items.iter().map(from_value).collect::<Option<_>>()?),
        Value::Object(map) => O::M(
            map.iter()
                .map(|(k, v)| Some((k.clone(), from_value(v)?)))
                .collect::<Option<_>>()?,
        ),
    })
}

/// One `re.sub(re.escape(path) + r"(?=$|[/\s,;:)\]'\"])(?:/[^\s,;)\]'\"]*)?",
/// label, text)`.
fn sub_path(text: &str, path: &str, label: &str) -> String {
    let stop = |c: char| py_space(c) || matches!(c, ',' | ';' | ')' | ']' | '\'' | '"');
    let mut out = String::new();
    let mut i = 0;
    while i <= text.len() {
        let rest = &text[i..];
        if let Some(after) = rest.strip_prefix(path) {
            let next = after.chars().next();
            if next.is_none_or(|c| c == '/' || c == ':' || stop(c)) {
                let mut end = path.len();
                if let Some(tail) = after.strip_prefix('/') {
                    end += 1 + tail.find(stop).unwrap_or(tail.len());
                }
                out.push_str(label);
                i += end;
                if end == 0 {
                    break;
                }
                continue;
            }
        }
        let Some(c) = rest.chars().next() else {
            break;
        };
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// `start.redact(obj, names)`: every string value, longest path first;
/// keys stay as they are.
fn redact(value: &O, names: &[(String, String)]) -> O {
    match value {
        O::S(text) => {
            let mut order: Vec<&(String, String)> = names.iter().collect();
            order.sort_by_key(|(path, _)| std::cmp::Reverse(path.chars().count()));
            let mut text = text.clone();
            for (path, label) in order {
                if !path.is_empty() && text.contains(path.as_str()) {
                    text = sub_path(&text, path, label);
                }
            }
            O::S(text)
        }
        O::L(items) => O::L(items.iter().map(|v| redact(v, names)).collect()),
        O::M(pairs) => O::M(
            pairs
                .iter()
                .map(|(k, v)| (k.clone(), redact(v, names)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn text_of(value: Option<&Value>) -> &str {
    value.and_then(Value::as_str).unwrap_or("")
}

/// `machine.role()`: `info().get("role", "personal")`, text only.
fn machine_role(root: &Path) -> Option<O> {
    if !root.join("machine.yaml").exists() {
        return Some(st("personal"));
    }
    let data =
        careerbrew_workday::read_yaml(root, "machine.yaml", Value::Object(Map::new())).ok()?;
    match data {
        Value::Object(map) => match map.get("role") {
            None => Some(st("personal")),
            Some(Value::String(text)) => Some(st(text.clone())),
            Some(_) => None,
        },
        other if !truthy(&other) => Some(st("personal")),
        _ => None,
    }
}

/// Python stops on a goals file it cannot walk. One line says so, before the
/// first write. `Some(None)` goes on, and `None` hands over: Python may read a
/// file with a stray byte-order mark.
pub(crate) fn goals_stop(root: &Path) -> Option<Option<Outcome>> {
    let Ok(vault) = careerbrew_vault::transfer::Context::from_env() else {
        return Some(None);
    };
    let path = root.join("goals.yaml");
    if std::fs::symlink_metadata(&path).is_err() {
        return Some(None);
    }
    let goals = vault
        .store()
        .read_text(&path, None, false)
        .ok()
        .flatten()
        .and_then(|text| careerbrew_vault::json_yaml::yaml_read(&text).ok());
    if goals.is_some_and(|goals| crate::steps::rust28c::goals_queue_reads(&goals)) {
        return Some(None);
    }
    if crate::steps::rust28c::stray_mark(&vault.store(), root, "goals.yaml") {
        return None;
    }
    Some(Some(crate::steps::rust16::fail(
        "cannot read goals.yaml; fix it with `careerbrew data edit goals.yaml` or restore it from a good backup",
        "US-94",
    )))
}

/// `mode.job_search_active`: a job-search or interview goal ahead or
/// undated, or `jobs search-start` set. None refuses a date Python may read
/// another way.
fn job_search(root: &Path, today: &str) -> Option<bool> {
    let search =
        careerbrew_workday::read_json(root, "jobs/search.json", Value::Object(Map::new())).ok()?;
    match search.get("started") {
        // A text that is no date counts as no start, as in `search.settings`.
        Some(Value::String(day)) if crate::steps::rust16::iso_date(day).is_some() => {
            return Some(true);
        }
        _ => {}
    }
    let goals =
        careerbrew_workday::read_yaml(root, "goals.yaml", Value::Object(Map::new())).ok()?;
    let queue = match goals.get("queue") {
        Some(Value::Array(items)) => items.iter().collect(),
        None | Some(Value::Null) => goals
            .get("upcoming")
            .filter(|goal| truthy(goal))
            .into_iter()
            .collect::<Vec<_>>(),
        // An empty text or mapping has no goals; `goals_stop` took the rest.
        Some(_) => Vec::new(),
    };
    for goal in queue {
        if !matches!(text_of(goal.get("kind")), "interview" | "job-search") {
            continue;
        }
        match goal.get("date") {
            Some(Value::String(date)) if date.as_str() >= today => return Some(true),
            Some(Value::String(date)) if !date.is_empty() => {}
            Some(other) if truthy(other) => return None,
            _ => return Some(true),
        }
    }
    Some(false)
}

/// `mode.decide` with `plugins` installed company plugins; `searching` is an
/// active job search.
fn mode(role: &O, argument: &str, plugins: usize, searching: bool) -> O {
    let corporate = matches!(role, O::S(r) if r == "corporate");
    let mut chosen: Vec<(&str, String)> = Vec::new();
    let mut skipped: Vec<(&str, &str)> = Vec::new();
    if corporate {
        if plugins == 0 {
            chosen.push((
                "corporate-setup",
                "corporate machine and no company plugin is installed".to_owned(),
            ));
        } else {
            skipped.push(("corporate-setup", "a company plugin is installed"));
        }
        chosen.push((
            "work-day",
            "corporate machine: the work day runs the plugin's steps".to_owned(),
        ));
    } else {
        skipped.push(("corporate-setup", "personal machine"));
        skipped.push(("work-day", "personal machine: no company steps"));
        if searching {
            chosen.push((
                "job-switch",
                "a job search is active: study comes first".to_owned(),
            ));
        } else {
            skipped.push((
                "job-switch",
                "no active job search (no job-search or interview goal ahead, no `jobs search-start`)",
            ));
        }
        chosen.push((
            "indie",
            "personal machine: personal repos are income bets".to_owned(),
        ));
    }
    skipped.push(("learn", "runs only when asked: `/work learn <topic>`"));
    if !corporate {
        skipped.push(("plan", "runs only when asked: `/work plan <plan>`"));
    }
    skipped.push(("app", "runs only when asked: `/work app`"));
    skipped.push(("checkup", "runs only when asked: `/work checkup`"));
    skipped.push(("grind", "runs only when asked: `/work grind`"));
    let argument = if crate::steps::work_visit::retired(argument) {
        ""
    } else {
        argument
    };
    let stripped = argument.trim_matches(py_space);
    let lower = stripped.to_lowercase();
    // `--force` belongs to the source refresh, so it never names a track.
    let words: Vec<&str> = lower
        .split(py_space)
        .filter(|word| *word != "--force")
        .map(|word| word.trim_matches(|c: char| ".,;:!?".contains(c)))
        .filter(|word| !word.is_empty())
        .collect();
    let first = words.first().copied().unwrap_or("");
    // `/work ?` has no word, and still names none of the tracks.
    let marks = lower
        .split(py_space)
        .find(|word| !word.is_empty() && *word != "--force");
    let named = if first.is_empty() {
        marks.unwrap_or("")
    } else {
        first
    };
    // A word of `mode.arguments`, or a track's own id.
    let selectable = || {
        TRACKS
            .iter()
            .map(|t| t.0)
            .filter(|id| *id != "corporate-setup")
    };
    let asked = ARGUMENTS
        .iter()
        .find(|(word, _)| *word == first)
        .map(|p| p.1)
        .or_else(|| selectable().find(|id| *id == first));
    let passed = PASS_THROUGH.iter().any(|phrase| {
        let phrase: Vec<&str> = phrase.split(' ').collect();
        words.starts_with(&phrase)
    });
    let mut refused = String::new();
    if let Some(asked) = asked {
        if PERSONAL_ONLY.contains(&asked) && corporate {
            refused = format!("`{first}` is personal-only and this machine's role is corporate");
        } else {
            chosen = vec![(asked, format!("asked for: `/work {stripped}`"))];
            skipped = Vec::new();
        }
    } else if !named.is_empty() && !passed {
        // Nothing else starts in place of a word that names nothing.
        let known: Vec<&str> = selectable()
            .filter(|id| !(corporate && PERSONAL_ONLY.contains(id)))
            .collect();
        refused = format!("I do not know `{named}`; tracks: {}", known.join(", "));
        skipped.extend(
            chosen
                .drain(..)
                .map(|(id, _)| (id, "not started: the `/work` argument names no track")),
        );
    }
    let tracks = chosen
        .iter()
        .filter_map(|(id, why)| {
            let track = TRACKS.iter().find(|t| t.0 == *id)?;
            Some(obj(vec![
                ("id", st(*id)),
                ("why", st(why.clone())),
                ("skills", O::L(track.1.iter().map(|s| st(*s)).collect())),
                ("start", st(track.2)),
                ("done_when", st(track.3)),
            ]))
        })
        .collect();
    let skipped = skipped
        .iter()
        .map(|(track, why)| obj(vec![("track", st(*track)), ("why", st(*why))]))
        .collect();
    obj(vec![
        ("role", role.clone()),
        ("tracks", O::L(tracks)),
        ("skipped", O::L(skipped)),
        // A refused word stays in `refused` only.
        (
            "argument",
            st(if refused.is_empty() { stripped } else { "" }),
        ),
        ("refused", st(refused)),
        (
            "arguments",
            O::M(
                ARGUMENTS
                    .iter()
                    .filter(|(_, v)| !(corporate && PERSONAL_ONLY.contains(v)))
                    .map(|(k, v)| ((*k).to_owned(), st(*v)))
                    .collect(),
            ),
        ),
        (
            "pass_through",
            O::L(PASS_THROUGH.iter().map(|s| st(*s)).collect()),
        ),
    ])
}

/// The keys of one planned step, in the order `steps.entry`,
/// `steps.declared` and `plan.build` add them (`source` is added here).
const STEP_KEYS: &[&str] = &[
    "step",
    "from",
    "scope",
    "after",
    "long_running",
    "operator_turn",
    "uses",
    "verify",
    "timeout",
    "about",
    "cycle",
    "watch",
    "review_ask_cycle",
    "path",
    "user_only",
    "source_error",
];

/// The keys of `status.blank`, the order of every dashboard row.
const ROW_KEYS: &[&str] = &[
    "step",
    "status",
    "summary",
    "needs_you",
    "link",
    "at",
    "started",
    "attempt",
    "retry",
    "timed_out",
    "verify",
    "error_class",
    "next",
    "ended",
    "seconds",
];

/// `cli._public_workday_about`: a careerbrew step's `about` only when its
/// file is one of the repository's own declared workflows.
pub fn public_about(step: &Value, root: &Path, repo: &Path, home: &Path) -> String {
    let path = text_of(step.get("path"));
    if text_of(step.get("from")) != "careerbrew" || path.is_empty() {
        return String::new();
    }
    let expanded = if path == "~" || path.starts_with("~/") {
        format!(
            "{}{}",
            home.display().to_string().trim_end_matches('/'),
            &path[1..]
        )
    } else {
        path.to_owned()
    };
    let target = careerbrew_setup::resolved(Path::new(&expanded));
    let data = careerbrew_setup::resolved(root);
    let private = careerbrew_setup::resolved(&repo.join("private"));
    if target.starts_with(&data) || target.starts_with(&private) {
        return String::new();
    }
    let Ok(inventory) = careerbrew_setup::workflow::repository(repo) else {
        return String::new();
    };
    let known = inventory
        .entries
        .iter()
        .any(|entry| careerbrew_setup::resolved(&entry.path) == target);
    // Only the three shipped part paths can supply a public description.
    let part = ["app.md", "checkup.md", "grind.md"].iter().any(|file| {
        let path = repo.join("skills/careerbrew-work-day/parts").join(file);
        path == target && path.is_file()
    });
    if inventory.problems.is_empty() && (known || part) {
        text_of(step.get("about")).to_owned()
    } else {
        String::new()
    }
}

/// `str(PurePosixPath(text))` for an absolute or `~` path: no `.` parts
/// and no repeated or trailing `/`.
fn pure_path(text: &str) -> String {
    if !(text.starts_with('/') || text.starts_with('~')) {
        return text.to_owned();
    }
    let lead = if text.starts_with("//") && !text.starts_with("///") {
        "//"
    } else if text.starts_with('/') {
        "/"
    } else {
        ""
    };
    let parts: Vec<&str> = text
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    format!("{lead}{}", parts.join("/"))
}

/// One planned step in Python's key order; `hidden` applies `cmd_day_run`'s
/// public form (`about`, `verify`, `cycle`, `review_ask_cycle`, `watch`).
fn step_o(step: &Value, source: O, about: Option<String>) -> Option<O> {
    let map = step.as_object()?;
    for key in map.keys() {
        if !STEP_KEYS.contains(&key.as_str())
            && !matches!(key.as_str(), "stage" | "why" | "ready_when")
        {
            return None;
        }
    }
    let hidden = about.is_some();
    let mut pairs: Vec<(String, O)> = Vec::new();
    for key in STEP_KEYS {
        let Some(value) = map.get(*key) else {
            continue;
        };
        let item = match (*key, &about) {
            ("about", Some(public)) => st(public.clone()),
            ("verify" | "cycle" | "review_ask_cycle", Some(_)) => O::B(truthy(value)),
            // `str(Path)` drops the `.` parts an Agentfile source path
            // (`./commands`) leaves in the native resolver's path.
            ("path", _) => match value.as_str() {
                Some(text) => st(pure_path(text)),
                None => from_value(value)?,
            },
            ("watch", Some(_)) => O::L(
                value
                    .as_array()?
                    .iter()
                    .map(|i| {
                        i.as_str()
                            .map(|t| st(t.split_once(':').map_or(t, |(head, _)| head)))
                    })
                    .collect::<Option<_>>()?,
            ),
            _ => from_value(value)?,
        };
        pairs.push(((*key).to_owned(), item));
    }
    pairs.push(("source".to_owned(), source));
    pairs.push(("stage".to_owned(), from_value(map.get("stage")?)?));
    pairs.push(("why".to_owned(), from_value(map.get("why")?)?));
    let ready = map.get("ready_when")?.as_object()?;
    let mut when = Vec::new();
    for key in [
        "after",
        "scope_free",
        "resources_free",
        "runs_alone",
        "signin_required",
    ] {
        when.push((key.to_owned(), from_value(ready.get(key)?)?));
    }
    if ready.len() != when.len() {
        return None;
    }
    pairs.push(("ready_when".to_owned(), O::M(when)));
    if hidden && !map.contains_key("review_ask_cycle") {
        pairs.push(("review_ask_cycle".to_owned(), O::B(false)));
    }
    Some(O::M(pairs))
}

/// One open question record: its stored keys (sorted on disk), then the
/// `day` and `age` `questions.open_records` adds.
fn question_o(q: &Value) -> Option<O> {
    let map = q.as_object()?;
    let mut pairs = Vec::new();
    for (key, value) in map {
        if key != "day" && key != "age" {
            pairs.push((key.clone(), from_value(value)?));
        }
    }
    for key in ["day", "age"] {
        pairs.push((key.to_owned(), from_value(map.get(key)?)?));
    }
    Some(O::M(pairs))
}

/// `questions.public(q)`.
fn question_public(q: &Value) -> Option<O> {
    let map = q.as_object()?;
    let mut pairs = Vec::new();
    for key in [
        "id",
        "step",
        "steps",
        "source",
        "createdAt",
        "day",
        "closed",
        "closedAt",
        "age",
        "state",
        "why",
    ] {
        if let Some(value) = map.get(key) {
            let mut item = from_value(value)?;
            if key == "source" && value.as_str().is_some_and(|s| s.starts_with("plugin:")) {
                item = st("plugin");
            }
            pairs.push((key.to_owned(), item));
        }
    }
    let recheck = text_of(map.get("recheck"));
    if map.get("recheck").is_some_and(|v| !v.is_string()) {
        return None;
    }
    pairs.push((
        "recheck".to_owned(),
        st(careerbrew_workday::questions::kind(recheck)),
    ));
    let options = match map.get("options") {
        None => 0,
        Some(Value::Array(items)) => items.len() as i64,
        Some(_) => return None,
    };
    pairs.push(("options".to_owned(), O::I(options)));
    Some(O::M(pairs))
}

pub(crate) fn day_run(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let mut started = false;
    build_run(args, ctx, &mut started).or_else(|| {
        started.then(|| {
            let why = if crate::steps::closed_home(&ctx.root) {
                "careerbrew cannot write to its data folder, so give this command write access to it (an agent sandbox can also refuse the write)"
            } else {
                "could not finish reading the work-day plan"
            };
            crate::steps::rust16::fail(why, "US-94")
        })
    })
}

fn build_run(args: &Parsed, ctx: &Ctx, started: &mut bool) -> Option<Outcome> {
    use chrono::Datelike;
    let hidden = !ctx.business_visibility()?;
    if !hidden && !crate::steps::unowned::utf8_stdout() {
        return None;
    }
    let json = args.flag("json");
    let root = ctx.root.as_path();
    if let Some(stop) = goals_stop(root)? {
        return Some(stop);
    }
    let growth = careerbrew_projects::growth::grow_goal(root).ok()?.is_some();
    let plan = match plan_result(
        ctx,
        Opts {
            started: true,
            reader: Some(crate::steps::rust15::DayReader::Run),
            growth,
            extra_rows: true,
            team: true,
            used: true,
            records: true,
            ended: true,
            stamped: true,
            pages_off: true,
            empty_days: true,
            report_timeout: true,
            ..Opts::default()
        },
    )? {
        Ok(plan) => plan,
        Err(error) if error.class == "StepError" => {
            return crate::steps::said(
                crate::steps::rust16::fail(&error.message, "US-94"),
                &ctx.say_terms()?,
                crate::steps::Said::One,
            )
        }
        Err(_) => return None,
    };
    if let Some(stop) = crate::steps::rust15::pm_input_stop(root, &plan.prior) {
        return Some(stop);
    }
    let repo = crate::steps::unowned::repo_root()?;
    let home = PathBuf::from(std::env::var("HOME").ok()?);
    if !home.is_absolute() {
        return None;
    }
    let settings =
        careerbrew_workday::read_yaml(root, "settings.yaml", Value::Object(Map::new())).ok()?;
    let probe = rest::signin_probe(&settings)?;
    let wanted: Vec<String> = match settings.get("work_checkouts") {
        None => vec!["careerbrew".to_owned()],
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| v.as_str().map(str::to_owned))
            .collect::<Option<_>>()?,
        Some(_) => return None,
    };
    let argument = match std::env::var("CAREERBREW_WORK_ARGS") {
        Ok(value) => value,
        Err(std::env::VarError::NotPresent) => String::new(),
        Err(_) => return None,
    };

    // Every refusal before the first write.
    let mut lookup = CheckoutLookup::new();
    let mut sources = Vec::new();
    let mut need_signin = Vec::new();
    let mut names = Vec::new();
    for step in &plan.steps {
        let name = step.get("step").and_then(Value::as_str)?.to_owned();
        if name.contains('\\') {
            return None;
        }
        let from = step.get("from").and_then(Value::as_str)?;
        if !matches!(from, "careerbrew" | "settings") && !from.starts_with("plugin:") {
            return None;
        }
        let uses: Vec<&str> = match step.get("uses") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items.iter().map(Value::as_str).collect::<Option<_>>()?,
            Some(_) => return None,
        };
        let mut outs = Vec::new();
        for u in &uses {
            if let Some(raw) = u.strip_prefix("checkout:") {
                outs.push((raw.to_owned(), rest::checkout_path(raw, &home)?));
            }
        }
        if uses.iter().any(|u| u.starts_with("browser:")) {
            need_signin.push(name.clone());
        }
        if let Some(path) = step.get("path").and_then(Value::as_str) {
            if !path.is_empty() {
                expand(path, &home)?;
            }
        }
        names.push(name.clone());
        let source = step_source(root, step, &plan.installed, &mut lookup)?;
        sources.push((name, outs, source));
    }
    super::projects_ok(root)?;
    machine_ok(root)?;
    let role = machine_role(root)?;
    let day = careerbrew_workday::today();
    let searching =
        !matches!(&role, O::S(r) if r == "corporate") && job_search(root, &day.to_string())?;
    let at = careerbrew_workday::now();
    let rel = format!("day/work-{day}.json");
    let data = if root.join(&rel).exists() {
        careerbrew_workday::read_json(root, &rel, Value::Object(Map::new())).ok()?
    } else {
        Value::Object(Map::new())
    };
    let record = match data.get("start") {
        Some(Value::Object(map)) => map.clone(),
        _ => Map::new(),
    };
    let sign = match record.get("signin") {
        Some(Value::Object(map)) => map.clone(),
        Some(other) if truthy(other) => return None,
        _ => Map::new(),
    };

    // `stages.build`'s stage view, with `start.late`.
    let configured = settings
        .get("work_steps")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let timeout = settings
        .get("work_step_timeout")
        .and_then(Value::as_i64)
        .unwrap_or(30);
    let sets = plugin_steps(&plan.installed);
    let mut found = careerbrew_workday::steps::declared(root, &configured, &sets, timeout).ok()?;
    // The plan's gate answer, so the on-call check runs once.
    found.retain_mut(|step| {
        if let Some(map) = step.as_object_mut() {
            map.remove("teams");
            map.remove("oncall");
        }
        !plan.skipped.iter().any(|s| step["step"] == s.step.as_str())
    });
    let mut late = BTreeSet::new();
    if text_of(sign.get("status")) == "failed" {
        late.extend(need_signin.iter().cloned());
    }
    let (_, view) = careerbrew_workday::stages::build(&found, &late).ok()?;

    let raw_rows = careerbrew_workday::status::rows(root, &names, day).ok()?;
    let flags = careerbrew_workexec::timing::flags(root, &raw_rows, day).ok()?;
    let open = careerbrew_workday::questions::open_records(root, day).ok()?;
    let handled = careerbrew_workday::status::handled(root, day).ok()?;
    let counts = careerbrew_workday::status::counts(&raw_rows);
    let mut rows = Vec::new();
    for (step, row) in plan.steps.iter().zip(&raw_rows) {
        let map = row.as_object()?;
        let mut pairs = Vec::new();
        for key in ROW_KEYS {
            pairs.push(((*key).to_owned(), from_value(map.get(*key)?)?));
        }
        let long = step.get("long_running").and_then(Value::as_bool)?;
        let overdue = if long || text_of(row.get("status")) != "running" {
            false
        } else {
            let minutes = step.get("timeout").and_then(Value::as_i64)?;
            careerbrew_workexec::gate::overdue(row, minutes, at)
        };
        pairs.push(("overdue".to_owned(), O::B(overdue)));
        let flag = flags.get(text_of(map.get("step")))?;
        pairs.push(("median".to_owned(), from_value(flag.get("median")?)?));
        pairs.push(("slow".to_owned(), from_value(flag.get("slow")?)?));
        rows.push((row, overdue, pairs));
    }
    let title = {
        let weekday = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        let month = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        format!(
            "Work day {} {} {}",
            weekday[day.weekday().num_days_from_monday() as usize],
            month[day.month0() as usize],
            day.day()
        )
    };
    let corporate = matches!(&role, O::S(r) if r == "corporate");
    let rule = if corporate {
        format!("Corporate machine: company content goes only to the company plugin, never to a public repo; never push from this machine. {DRAFTS}")
    } else {
        format!("Personal machine: no company content on this machine. {DRAFTS}")
    };
    let role_text = match &role {
        O::S(r) => r.clone(),
        _ => return None,
    };
    let count = |key: &str| counts.get(key).copied();

    // `start.checkouts(declared)` and `start.labels(declared)`, as the day
    // start reads them.
    let self_top = toplevel_in(&repo, &mut lookup);
    let want_self = wanted.iter().any(|w| w == "careerbrew");
    let mut found_tops: Vec<(String, Vec<String>, bool)> = Vec::new();
    let mut add = |top: Option<String>, why: String, dev: bool| {
        let Some(top) = top else { return };
        if !want_self && Some(&top) == self_top.as_ref() {
            return;
        }
        match found_tops.iter_mut().find(|(t, _, _)| *t == top) {
            Some((_, reasons, is_dev)) => {
                if !reasons.contains(&why) {
                    reasons.push(why);
                }
                *is_dev |= dev;
            }
            None => found_tops.push((top, vec![why], dev)),
        }
    };
    for w in &wanted {
        if w == "careerbrew" {
            add(
                toplevel_in(&repo, &mut lookup),
                "careerbrew".to_owned(),
                true,
            );
        } else {
            let path = rest::checkout_path(w, &home)?;
            add(
                toplevel_in(Path::new(&path), &mut lookup),
                "setting".to_owned(),
                true,
            );
        }
    }
    for p in plan.installed.iter().filter(|p| !local_path(p).is_empty()) {
        add(
            toplevel_in(Path::new(local_path(p)), &mut lookup),
            format!("plugin:{}", p.name),
            true,
        );
    }
    for (name, outs, source) in &sources {
        for (_, path) in outs {
            add(
                toplevel_in(Path::new(path), &mut lookup),
                format!("uses:{name}"),
                true,
            );
        }
        add(source.clone(), format!("step:{name}"), false);
    }

    if !json {
        let terms = ctx.say_terms()?;
        let mut text = format!(
            "{title} ({role_text} machine): {} step(s); {} done, {} running, {} waiting, {} blocked, {} failed, {} need(s) you\n",
            plan.steps.len(),
            count("done")?,
            count("running")?,
            count("waiting")?,
            count("blocked")?,
            count("failed")?,
            count("needs_you")?,
        );
        text.push_str(&rule);
        text.push('\n');
        for name in careerbrew_workday::steps::missing_about(&plan.steps) {
            text.push_str(&format!("warn: {name} has no `about` and its file has no description; add `about:` to its work step (docs/plugins.md)\n"));
        }
        for (n, ((step, (row, overdue, _)), (_, _, source))) in
            plan.steps.iter().zip(&rows).zip(&sources).enumerate()
        {
            let name = step.get("step").and_then(Value::as_str)?;
            let from = step.get("from").and_then(Value::as_str)?;
            let status = row.get("status").and_then(Value::as_str)?;
            let stage = step.get("stage").and_then(Value::as_i64)?;
            let origin = if from == "careerbrew" {
                String::new()
            } else {
                format!(" (from {from})")
            };
            let missing = if step
                .get("path")
                .and_then(Value::as_str)
                .is_some_and(|p| !p.is_empty())
            {
                ""
            } else {
                "  [not installed here]"
            };
            let flag = if *overdue {
                "  [overdue: run careerbrew day check]"
            } else {
                ""
            };
            let commit = source
                .as_ref()
                .map(|top| commit(Path::new(top)))
                .unwrap_or_default();
            let src = if commit.is_empty() {
                String::new()
            } else {
                format!("  [{}]", commit.chars().take(8).collect::<String>())
            };
            let summary = match row.get("summary") {
                Some(value) if !hidden && truthy(value) => format!("  {}", value.as_str()?),
                _ => String::new(),
            };
            text.push_str(&format!(
                "  {}. {name:<24} {status:<8} stage {stage}{origin}{missing}{flag}{src}{summary}\n",
                n + 1
            ));
        }
        text.push_str(&format!(
            "stages: {}; why each step waits: careerbrew day run --json (steps[].why)\n",
            view.len()
        ));
        for s in &plan.skipped {
            text.push_str(&format!("skipped {}: {}\n", s.step, s.why));
        }
        if !open.is_empty() {
            text.push_str(&format!(
                "questions: {} open; asked at 09:00 and 16:00: careerbrew day question due\n",
                open.len()
            ));
        }
        if !handled.is_empty() {
            text.push_str(&format!(
                "handled today: {} checkout(s) or PR(s); later steps skip them\n",
                handled.len()
            ));
        }
        text.push_str("agents: careerbrew day run --json; update a row: careerbrew day update <step> --status <status>; the page: careerbrew day render\n");
        plan_locks_ready(root, &plan)?;
        crate::steps::rust15::make_copies_dir(root, &plan.steps)?;
        *started = true;
        plan_locks(root, &plan)?;
        return crate::steps::said(
            crate::steps::rust16::out(text, 0),
            &terms,
            crate::steps::Said::Lines,
        );
    }

    // `start.view`'s checkouts: a dev checkout is watched before a clone of
    // its remote.
    let mut priority: Vec<usize> = (0..found_tops.len()).collect();
    priority.sort_by_key(|&i| !found_tops[i].2);
    let mut first_of: Vec<(String, usize)> = Vec::new();
    let mut duplicate_of = vec![String::new(); found_tops.len()];
    for i in priority {
        let key = rest::remote_key(&found_tops[i].0);
        if key.is_empty() {
            continue;
        }
        match first_of.iter().find(|(k, _)| *k == key) {
            Some((_, first)) => duplicate_of[i] = shown(&found_tops[*first].0),
            None => first_of.push((key, i)),
        }
    }
    let mut checkouts = Vec::new();
    let mut watch = Vec::new();
    for (i, (top, why, _)) in found_tops.iter().enumerate() {
        checkouts.push(obj(vec![
            ("path", st(shown(top))),
            ("for", strs(why)),
            ("commit", st(commit(Path::new(top)))),
            ("duplicate_of", st(duplicate_of[i].clone())),
        ]));
        if duplicate_of[i].is_empty() {
            watch.push(st(shown(top)));
        }
    }
    let self_shown = shown(
        &self_top
            .clone()
            .unwrap_or_else(|| repo.display().to_string()),
    );
    let mut labels: Vec<(String, String)> = Vec::new();
    for (top, why, _) in &found_tops {
        let path = shown(top);
        if path != self_shown {
            labels.push((path, why[0].clone()));
        }
    }
    plugin_labels(&plan.installed, &mut labels);
    for (name, outs, _) in &sources {
        for (raw, path) in outs {
            for key in [raw.clone(), shown(path)] {
                if !labels.iter().any(|(k, _)| *k == key) {
                    labels.push((key, format!("uses:{name}")));
                }
            }
        }
    }

    // `record.get("preflight") or preflight()`.
    let preflight = match record.get("preflight") {
        Some(saved) if truthy(saved) => from_value(saved)?,
        _ => {
            let agents = primary_agents(&home)?;
            let agentfile = home.join(".config/agentbrew/Agentfile.yaml");
            if agentfile.exists() {
                let text = std::fs::read_to_string(&agentfile).ok()?;
                careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
            }
            careerbrew_setup::workflow::repository(&repo).ok()?;
            let shell_env = env_text("SHELL")?;
            py_name(&shell_env)?;
            let goal = env_text("CAREERBREW_GOAL_ACTIVE")?;
            for key in ["CAREERBREW_CLAUDE_CONFIG", "CAREERBREW_CODEX_CONFIG"] {
                let value = env_text(key)?;
                if !value.is_empty() {
                    expand(&value, &home)?;
                }
            }
            let mut checks = shell_rows(&shell_env)?;
            checks.extend(mcp_rows(&home)?);
            checks.extend(workflow_rows(
                &repo,
                &home,
                &plan.steps,
                &agents,
                &plan.installed,
                &plan.skipped,
            )?);
            checks.push(cron_row(&goal, root)?);
            O::L(checks.iter().map(from_j).collect())
        }
    };
    let trap_file =
        careerbrew_setup::resolved(&repo).join("skills/careerbrew-work-day/shell-traps.md");
    let sign_steps = match sign.get("steps") {
        Some(value) => from_value(value)?,
        None => strs(&need_signin),
    };
    let sign_status = match sign.get("status") {
        Some(value) => from_value(value)?,
        None => st("not run"),
    };
    let signin_questions = open
        .iter()
        .filter(|q| text_of(q.get("id")) == "signin")
        .map(question_o)
        .collect::<Option<Vec<_>>>()?;
    let handoff = match record.get("handoff") {
        Some(saved) if truthy(saved) => from_value(saved)?,
        _ => obj(vec![("from", st("")), ("items", O::L(Vec::new()))]),
    };
    let operator_turn: Vec<String> = plan
        .steps
        .iter()
        .filter(|s| s.get("operator_turn").and_then(Value::as_bool) == Some(true))
        .map(|s| text_of(s.get("step")).to_owned())
        .collect();
    let operator_blocked: Vec<String> = plan
        .steps
        .iter()
        .filter(|s| {
            s.get("ready_when")
                .and_then(|r| r.get("signin_required"))
                .and_then(Value::as_bool)
                == Some(true)
        })
        .map(|s| text_of(s.get("step")).to_owned())
        .collect();
    let start_of_day = obj(vec![
        ("command", st("careerbrew day start")),
        ("rule", st(START_RULE)),
        (
            "ran_at",
            match record.get("at") {
                Some(value) => from_value(value)?,
                None => st(""),
            },
        ),
        ("checkouts", O::L(checkouts)),
        ("watch", O::L(watch)),
        (
            "refresh",
            match record.get("refresh") {
                Some(value) => from_value(value)?,
                None => O::L(Vec::new()),
            },
        ),
        ("preflight", preflight),
        ("traps", st(shown(&trap_file.display().to_string()))),
        (
            "signin",
            obj(vec![
                ("status", sign_status),
                ("steps", sign_steps),
                ("probe", O::B(!probe.is_empty())),
            ]),
        ),
        ("questions", O::L(signin_questions)),
        ("handoff", handoff),
        ("operator_turn", strs(&operator_turn)),
        ("operator_turn_blocked", strs(&operator_blocked)),
    ]);

    let mut steps = Vec::new();
    for (step, (_, _, source)) in plan.steps.iter().zip(&sources) {
        let source = match source {
            Some(top) => obj(vec![
                ("path", st(shown(top))),
                ("commit", st(commit(Path::new(top)))),
            ]),
            None => obj(vec![("path", O::N), ("commit", st(""))]),
        };
        let about = hidden.then(|| public_about(step, root, &repo, &home));
        steps.push(step_o(step, source, about)?);
    }
    let stages = view
        .iter()
        .map(|v| {
            Some(obj(vec![
                ("stage", from_value(v.get("stage")?)?),
                ("steps", from_value(v.get("steps")?)?),
                ("long_running", from_value(v.get("long_running")?)?),
            ]))
        })
        .collect::<Option<Vec<_>>>()?;
    let question_records = open
        .iter()
        .map(|q| {
            if hidden {
                question_public(q)
            } else {
                question_o(q)
            }
        })
        .collect::<Option<Vec<_>>>()?;
    let wrap = careerbrew_workexec::end::view(root, at).ok()?;
    let wrap_up = obj(vec![
        ("at", from_value(wrap.get("at")?)?),
        ("phase", from_value(wrap.get("phase")?)?),
        ("command", from_value(wrap.get("command")?)?),
        ("hold", from_value(wrap.get("hold")?)?),
        ("end_at", from_value(wrap.get("end_at")?)?),
    ]);
    let is_workday = |date| plan.is_workday(date);
    // Read the live sessions only after the sent update and projects have
    // been read under the two snapshot locks.
    plan_locks_ready(root, &plan)?;
    crate::steps::rust15::make_copies_dir(root, &plan.steps)?;
    *started = true;
    let mut due = careerbrew_projects::promises::due_chat(root, day).ok()?;
    // Keep the full morning handoff, but reserve the first slots for current work.
    let today = day.to_string();
    let overdue = due.partition_point(|item| item.date < today);
    due.rotate_left(overdue);
    let more_overdue = overdue.saturating_sub(3);
    due.truncate(due.len() - more_overdue);
    let mut chat = Vec::new();
    let view = careerbrew_day::promises::view::view_with_live(root, day, &is_workday, || {
        let live = careerbrew_sessions::sessions::load(root)?;
        let projects = live["sessions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|row| careerbrew_sessions::sessions::session_state(row, day) == "live")
            .filter_map(|row| row["project"].as_str().map(str::to_owned))
            .collect::<std::collections::BTreeSet<_>>();
        for item in due {
            let covered = projects.contains(&item.name) || projects.contains(&item.parent);
            let name = if hidden || item.parent.is_empty() || projects.contains(&item.name) {
                item.name
            } else {
                item.parent
            };
            chat.push(obj(vec![
                ("covered", O::B(covered)),
                ("session_project", st(name)),
                ("due", st(item.date)),
            ]));
        }
        Ok(projects)
    })
    .ok()?;
    let view = if hidden {
        careerbrew_day::promises::view::public(view)
    } else {
        view
    };
    let items = view["items"]
        .as_array()?
        .iter()
        .map(|row| {
            let mut fields = Vec::new();
            for key in [
                "promise",
                "title",
                "project",
                "session_project",
                "covered",
                "due",
                "weight",
                "status",
                "recorded",
                "review_ids",
            ] {
                if let Some(value) = row.get(key) {
                    fields.push((key.to_owned(), from_value(value)?));
                }
            }
            Some(O::M(fields))
        })
        .collect::<Option<Vec<_>>>()?;
    let pm_promises = obj(vec![
        ("missing", from_value(&view["missing"])?),
        ("needs_recording", from_value(&view["needs_recording"])?),
        ("from", from_value(&view["from"])?),
        ("items", O::L(items)),
        (
            "rule",
            st(if chat.is_empty() {
                PM_RULE.to_owned()
            } else {
                PM_RULE.replace("count these first", "count these after chat promises")
            }),
        ),
    ]);
    let attention = O::M(
        ATTENTION
            .iter()
            .map(|(key, emoji, means)| {
                (
                    (*key).to_owned(),
                    obj(vec![("emoji", st(*emoji)), ("means", st(*means))]),
                )
            })
            .collect(),
    );
    // `_workday_row`: the content-free fields, plus the row's texts for the
    // owner.
    let mut dash_rows = Vec::new();
    for (row, _, pairs) in &rows {
        let get = |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
        let mut out = vec![
            ("step".to_owned(), get("step")?),
            ("status".to_owned(), get("status")?),
            ("at".to_owned(), get("at")?),
            (
                "needs_you".to_owned(),
                O::B(!text_of(row.get("needs_you")).is_empty()),
            ),
        ];
        if row.get("needs_you").is_some_and(|v| !v.is_string()) {
            return None;
        }
        for key in [
            "started",
            "attempt",
            "overdue",
            "verify",
            "error_class",
            "next",
            "ended",
            "seconds",
            "median",
            "slow",
        ] {
            out.push((key.to_owned(), get(key)?));
        }
        if !hidden {
            let mut texts = Vec::new();
            for key in ["summary", "needs_you", "link"] {
                texts.push((key.to_owned(), get(key)?));
            }
            out.push(("text".to_owned(), O::M(texts)));
        }
        dash_rows.push(O::M(out));
    }
    let counts_o = O::M(
        [
            "waiting",
            "running",
            "done",
            "blocked",
            "failed",
            "needs_you",
        ]
        .iter()
        .map(|k| Some(((*k).to_owned(), O::I(count(k)?))))
        .collect::<Option<_>>()?,
    );
    let dashboard = obj(vec![
        ("title", st(title)),
        (
            "statuses",
            O::L(
                careerbrew_workday::status::STATUSES
                    .iter()
                    .map(|s| st(*s))
                    .collect(),
            ),
        ),
        ("counts", counts_o),
        ("rows", O::L(dash_rows)),
        ("update", st("careerbrew day update <step> --status <status> [--summary \"<one line>\"] [--needs-you \"<ask>\"] [--error-class <class>] [--link <url>]")),
        ("check", st("careerbrew day check")),
        ("render", st("careerbrew day render")),
    ]);
    let mut fields = vec![
        ("start_of_day", start_of_day),
        ("day", st(day.to_string())),
        ("machine", role.clone()),
        ("rule", st(rule)),
        (
            "mode",
            mode(&role, &argument, plan.installed.len(), searching),
        ),
        ("steps", O::L(steps)),
        (
            "about_missing",
            strs(&careerbrew_workday::steps::missing_about(&plan.steps)),
        ),
        ("stages", O::L(stages)),
        ("flow", st(FLOW)),
        ("truth", st(TRUTH)),
        ("handled_rule", st(HANDLED)),
        (
            "handled",
            O::M(
                handled
                    .iter()
                    .map(|(k, v)| (k.clone(), st(v.clone())))
                    .collect(),
            ),
        ),
        (
            "stop_only_for",
            O::L(STOP_ONLY_FOR.iter().map(|s| st(*s)).collect()),
        ),
        ("questions", st(QUESTIONS)),
        ("question_records", O::L(question_records)),
        ("watch", st(WATCH)),
        (
            "end_of_day",
            O::L(END_OF_DAY.iter().map(|s| st(*s)).collect()),
        ),
        ("wrap_up", wrap_up),
    ];
    // Only when the gate left something out: other plans stay as before.
    if !plan.skipped.is_empty() {
        let rows = plan.skipped.iter();
        let rows = rows.map(|s| obj(vec![("step", st(s.step.clone())), ("why", st(s.why))]));
        fields.push(("skipped", O::L(rows.collect())));
    }
    if !chat.is_empty() {
        fields.push(("chat_promises", obj(vec![
            ("items", O::L(chat)),
            ("more_overdue", O::I(more_overdue as i64)),
            ("rule", st("Recheck due chat promises first. Reuse each live session or open its session_project. Count each project once against work_session_cap before PM promises and ranked projects.")),
        ])));
    }
    if let Some(brief) = crate::steps::project_levels::brief(root, !hidden, None) {
        fields.push(("projects", from_value(&brief)?));
    }
    fields.extend([
        ("pm_promises", pm_promises),
        ("sessions", st(sessions_brief(&settings))),
        ("attention", attention),
        ("dashboard", dashboard),
    ]);
    let (_, fixes) = super::gate_part::fixes_file(root);
    if fixes.is_file() {
        fields.push(("fixes", st(shown(&fixes.to_string_lossy()))));
    }
    let plan_o = obj(fields);
    let mut got = if hidden {
        redact(&plan_o, &labels)
    } else {
        plan_o
    };
    // Computed on every run, so a goal change steers the next one (US-133).
    let repo = crate::steps::unowned::repo_root()?;
    // An explicitly configured, missing helper breaks only the growth panel.
    let missing = growth
        && std::env::var_os("CAREERBREW_NATIVE_BIN")
            .is_some_and(|path| !path.is_empty() && !std::path::Path::new(&path).is_file());
    let report = if missing {
        None
    } else {
        crate::steps::rust30::report(ctx, &repo, !hidden).and_then(|value| from_canon(&value))
    }
    .unwrap_or_else(|| {
        O::M(vec![(
            "error".to_owned(),
            O::S(crate::steps::rust30::NO_NATIVE.to_owned()),
        )])
    });
    if let O::M(pairs) = &mut got {
        pairs.push(("growth".to_owned(), report));
    }
    let mut stdout = String::new();
    dump(&got, &mut stdout);
    stdout.push('\n');
    Some(crate::steps::rust16::out(stdout, 0))
}

// ---------- Python's fixed text (`workday/plan.py`, `start.py`, `mode.py`,
// `work/sessions.py`, `day/pm_promises.py`) ----------
const DRAFTS: &str = "Every public issue, PR, message, or comment stays a draft until the user says yes; show the exact text first.";
const STOP_ONLY_FOR: &[&str] = &[
    "A merge conflict you cannot resolve.",
    "A destructive or public action that needs approval.",
    "A choice only the user can make.",
];
const FLOW: &str = "First run `start_of_day` (`careerbrew day start`). Run /careerbrew inline, then run start_of_day.operator_turn quick dispatchers in readiness order in the main session, in the owner's initial turn, before waiting on background results. If an initial-turn dispatcher requires sign-in, mark it blocked with the existing sign-in ask and continue independent work; do not run it later from a background-started turn. Then run `careerbrew day check --json` and start each step when its ready list names it; recheck whenever a step finishes or becomes blocked. stages are only an earliest-start view, never a barrier. ready_when explains prerequisites and resources. Long-running steps start when their own dependencies and resources are ready. Use only the host's exposed controls; if it cannot dispatch in this turn, record the blocker rather than claiming it started. Never stop to ask continue.";
const TRUTH: &str = "Mark a row running when its step starts and done, blocked, or failed when it ends. A step with `verify` is done only when its verify command passes: `careerbrew day update <step> --status done` runs it and marks the row failed when it exits non-zero. blocked means the step waits on the user: pass --needs-you with the question. failed means something broke: pass --error-class env|auth|network|conflict|tool. Each such row's `next` is its next action. Before each dispatch and on every watch pass, run `careerbrew day check`: a running row past its `timeout` minutes goes back to waiting for one retry (run the step again), and is marked failed after the second timeout.";
const HANDLED: &str = "One step owns a checkout or a PR per day. Before a step works on one, skip it when `handled` lists it. After the step, record what it handled: `careerbrew day update <step> --handled checkout:<path> --handled pr:<repo>#<number>`.";
const QUESTIONS: &str = "A step never asks the user itself: it returns each question as a record and goes on. Save it with `careerbrew day question add <step> \"<the ask>\" --option <a> --option <b> --pick <your pick> --recheck <check>`, where the recheck says whether the item is still open: a command (exit 0 means still open; run without a shell, its output never read) or a link you check yourself. Put any follow-up goal text in the ask. Show only what `careerbrew day question due --json` lists (09:00 and 16:00; at once a leak, or a broken main after an hour). It rechecks the due ones and drops closed items. Check each `agent` item's link and close a done one (`careerbrew day question close <id>`). The sign-in ask from `careerbrew day start` is the one exception: ask it right away. In one batched ask, say for each item what it is, how old it is, what each option does, and your pick; close each item the user answers.";
const WATCH: &str = "After the steps, keep one watch loop: run `careerbrew day loop pass` and re-arm it at the `next pass at` time it prints (or keep `careerbrew day loop run` going in its own session); it runs the live feed and each step's `cycle` when its `watch` inputs change, so never start a step's own watch phase or a second timer. Record every cron, monitor, background agent, or session you start: `careerbrew day loop add --kind <kind> --id <id> --step <step>`. Run a long-running step in its own session, and any other step's long work in a background agent that returns only a short report.";
const END_OF_DAY: &[&str] = &["Wrap-up starts by clock (`wrap_up.at`: work_end minus work_wrap_minutes): the watch pass writes tomorrow's handoff and reminds the user once; keep the loop running.", "Add what only you know to the handoff: `careerbrew day handoff add <section> <text>` for each wait, lesson, and gotcha. Open PRs and open question records go in by themselves, each with its recheck.", "End the day with `careerbrew day end` (the first pass after work_end runs it by itself): it reads careerbrew's PM draft, writes the handoff, stops careerbrew's loops, and renders the page. Show its output; write no report of your own.", "Stop every loop it lists with its own tool, then `careerbrew day loop stop --id <id>`, until `careerbrew day loop end` exits 0."];
const START_RULE: &str = "Before stage 1, run `careerbrew day start` once: it fast-forwards every checkout below (never a reset; a checkout with local work is reported, not touched), checks the shell, and probes sign-in. Give every step's subagent the shell traps reference (`traps`) to read first. Ask the sign-in question (`questions`) right away, before stage 1: it is the day's only sign-in ask, and the steps that need sign-in run last.";
/// Whose items a project session acts on: the setting `work_scope` (#35).
const SCOPE_OWN: &str = " Work scope (`work_scope: own`): act only on issues and pull requests the user wrote or is assigned to, and draft only the reviews asked of them; show any other item and stop.";
const SCOPE_ALL: &str = " Work scope (`work_scope: all`): the owner opted in to work on other people's issues and pull requests too; public posts still wait for the user's yes.";
/// Only with the setting on (#106): the contract of a project session.
const MERGE_RULE: &str = " Merge rule (the owner turned `sessions_merge_own_approved` on): merge your own pull request without asking when all of these hold: it is approved, its checks are green, it has no open review thread, and it has no conflict. Then report the merge with the pull request link. In every other case, do not merge.";

fn sessions_brief(settings: &Value) -> String {
    let on = settings.get("sessions_merge_own_approved") == Some(&Value::Bool(true));
    let rule = if on { MERGE_RULE } else { "" };
    let all = settings.get("work_scope").and_then(Value::as_str) == Some("all");
    let scope = if all { SCOPE_ALL } else { SCOPE_OWN };
    format!("{SHARED_CONTRACT}{CONTRACT}{scope}{rule}")
}

const SHARED_CONTRACT: &str = "/goal <item>: <end state>, verified by <check> (repeat for every assigned item on this line)\nFill in line 1 before dispatch. Put it first in every brief, before any handoff. Start work-day children at the main session's effort. If that is the lowest level, request the next supported level. Verify the actual effort before dispatch. Use the session-start prompt to activate the goal. A cross-session message arrives as text and cannot start the native Stop hook. If activation for this goal is absent or unconfirmed, the child must load run-goal itself and follow its contract. Before accepting a stop report, the stop judge compares it to every item in the goal. Require verification for each done item. For each open item require Tried: the first attempt and at least two distinct authorized alternatives with their results, and Blocked because: the specific remaining dependency. Reject missing items, missing evidence or an untried available route. Continue independent work. Respect owner stops, wrap-up and access limits. Title the agent session `<emoji> <project>: <goal>`, the emoji from `careerbrew work session list --json` (`attention`); re-title it each time your state changes: when you save an ask, when it is answered, when you go idle, and when you hand off. Deliver in full: branch, tests, docs, PR, green checks, merge. Never ask the owner mid-run: save each ask with `careerbrew work session ask <id> ...`. Claim a shared PR before you write it (`careerbrew work claim take pr:<owner>/<repo>#<n> --session <id>`). End with `careerbrew work session handoff <id> \"<status and next step, then the Theory:, Metric:, Pivot:, Ambition:, Now: and Pivot reached: lines>\"`. ";
const CONTRACT: &str = "Project sessions: the main /work session runs only the work process (stages, rows, the watch loop, the one batched ask). Read `careerbrew work project list --json` first. Skip quiet projects and their owner questions until the return date; report any PM promise as deferred. Resume from the saved handoff. Each pressing project gets one long-lived session, reused all day: `careerbrew work session open <project> --id <session id>` records it or returns the live one (at most `work_session_cap` live; record nothing else for it with `day loop add`). Give that session the project's work and this contract. Read each task's full scope in its ticket or issue, not only the brief. Deliver tasks one at a time, in order. Finish every scope item, shipped and verified, before the next task. A plan, dry run, or list of questions alone is not delivery. Pause an affected task when blocked by an operator-only decision, approval, or outside wait; continue independent work. Batch foreseeable approvals up front, record blockers with `careerbrew work session ask`, and continue work that does not depend on them. Report each task with each scope item marked done or not done and its verification or blocker. After each subtask, state the goal status in one line and start or name the next goal step. End an owner reply with ranked next steps they can approve or pick now. If no owner action is needed, say so and name the next autonomous step; do not invent an ask. Before ending a turn, watch each external wait with a real monitor, scheduled wakeup, or the existing work-day loop with a recheck that covers it. Record new loops with `careerbrew day loop add`; do not create a second work-day timer. If the host cannot register a watch, say the wait is unwatched and why. Stop watching when work is done, blocked on the owner, or the work day ends. At the start of each project-session pass, read `careerbrew work project rules <project>`; if business-data policy refuses, block that project's pass and continue independent work. A project session writes through careerbrew, never through notes: each step `careerbrew work agent event <agent> \"<one line>\" --session <id>`, each project change `careerbrew work project update <project> <kind> \"<one line>\"`, each question `careerbrew work session ask <id> \"<the ask>\" --option ... --pick ... --recheck ...` (it never asks the user). Before it writes a shared thread or draft it claims it: `careerbrew work claim take slack-draft:<target> --session <id>` (exit 1: another session holds it, so skip it) and saves the draft with `careerbrew draft replace <target> --file <file> --session <id>`. Read every session with `careerbrew work session list --json`; the batched ask (`careerbrew day question due`) holds every session's questions. End of day: each session writes its project's handoff (`careerbrew work session handoff <id> \"<where it stands; the next step>\"`), then `careerbrew work session end --all` archives them and releases their claims.";
/// The xtask drift test reads the constant above by its `const` line.
pub(crate) fn shared_contract() -> &'static str {
    SHARED_CONTRACT
}
pub(crate) const ATTENTION: &[(&str, &str, &str)] = &[("now", "\u{1f534}", "needs the owner now: an open ask is saved, or it is blocked on an owner answer, approval, purchase or sign-in"), ("soon", "\u{1f7e1}", "needs a look soon: idle with open work and no ask, or its PR is ready for the owner's review"), ("working", "\u{1f7e2}", "working: running, or waiting only on CI or a job it holds a claim or watcher for"), ("done", "\u{26aa}", "done: it handed off, and its PR merged or nothing is left")];
type Track = (
    &'static str,
    &'static [&'static str],
    &'static str,
    &'static str,
);
const TRACKS: &[Track] = &[("corporate-setup", &["$(careerbrew where)/skills/careerbrew-corporate-setup/SKILL.md", "$(careerbrew where)/skills/careerbrew-corporate-plugin/SKILL.md"], "careerbrew machine ready", "the summary line of `careerbrew machine ready` says `corporate readiness: N/N`"), ("work-day", &["$(careerbrew where)/skills/careerbrew-work-day/SKILL.md"], "careerbrew day start", "`careerbrew day end` ran and `careerbrew day loop end` exits 0"), ("job-switch", &["$(careerbrew where)/skills/careerbrew-switch-strategy/SKILL.md", "$(careerbrew where)/skills/careerbrew-study-plan/SKILL.md", "$(careerbrew where)/skills/careerbrew-study-coach/SKILL.md", "$(careerbrew where)/skills/careerbrew-interview-drill/SKILL.md"], "careerbrew jobs week", "one study block is taught and graded (one forecast question, a card review or a full drill, which careerbrew times itself); `careerbrew jobs hours <h>` logged only untimed work (reading, calls)"), ("indie", &["$(careerbrew where)/skills/careerbrew-indie/SKILL.md"], "careerbrew indie run --json", "`careerbrew indie end` ran and `careerbrew indie review` wrote its page"), ("learn", &["$(careerbrew where)/skills/careerbrew-learn-project/SKILL.md"], "careerbrew learn list", "`careerbrew learn status <project>` shows the session's known % and the next review"), ("plan", &["$(careerbrew where)/skills/careerbrew-work-plan/SKILL.md"], "careerbrew where", "each host has one worker on a ready task or a stated reason for none, and each green worker PR is merged or sent back with review notes"), ("app", &["$(careerbrew where)/skills/careerbrew-work-day/parts/app.md"], "careerbrew", "the app is running and the start page was shown"), ("checkup", &["$(careerbrew where)/skills/careerbrew-work-day/parts/checkup.md"], "careerbrew where", "the checkup result and next steps were reported"), ("grind", &["$(careerbrew where)/skills/careerbrew-work-day/parts/grind.md"], "careerbrew where", "the queue is empty and the issue watch is running")];
const ARGUMENTS: &[(&str, &str)] = &[
    ("work", "work-day"),
    ("day", "work-day"),
    ("job", "job-switch"),
    ("study", "job-switch"),
    ("interview", "job-switch"),
    ("indie", "indie"),
    ("learn", "learn"),
    ("plan", "plan"),
    ("app", "app"),
    ("checkup", "checkup"),
    ("grind", "grind"),
];
/// Tracks a corporate machine never runs or names.
const PERSONAL_ONLY: &[&str] = &["job-switch", "indie", "plan"];
const PASS_THROUGH: &[&str] = &["end of day", "review", "teach", "lesson"];
const PM_RULE: &str = "If needs_recording is true, run day start then read the plan again. For decision-needs-review, ask the owner to review work promise outcomes; do not start a session for that item. Cover other open PM promises before ranked or stale projects and count these first against work_session_cap. For an unmatched promise, use its session_project as the project. If sent text is missing, read the sent update with an authorized chat tool and record it with day pm-sent first.";

#[cfg(test)]
mod merge_rule_tests {
    #[test]
    fn the_brief_holds_the_merge_rule_only_with_the_setting_on() {
        let brief = |text: &str| super::sessions_brief(&serde_json::from_str(text).unwrap());
        let off = brief("{}");
        assert!(!off.contains("Merge rule"));
        assert_eq!(brief(r#"{"sessions_merge_own_approved": false}"#), off);
        let on = brief(r#"{"sessions_merge_own_approved": true}"#);
        for part in [
            "approved",
            "green",
            "open review thread",
            "conflict",
            "link",
        ] {
            assert!(on.strip_prefix(&off).unwrap().contains(part), "{part}");
        }
    }
}
