//! Native Job hunt routes. Only a new public search starts the source reader.

mod classify;
pub mod cli;
mod compute;
mod model;
mod public;
mod rules;
mod sample;
mod view;

use crate::json::{self, J};
use careerbrew_career::{career_ops, search};
use careerbrew_vault::{atomic::StoreError, canon::Canon, lock, transfer::Context};
use indexmap::IndexMap;
use model::Report;
use serde_json::{json, Map, Value};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const PATH: &str = "/api/jobs/profession";
const INPUTS: &str = "jobs/profession.yaml";
const FOLDER: &str = "jobs/profession";

pub struct Failure {
    pub status: u16,
    pub message: String,
    pub class: Option<&'static str>,
}

type ApiResult<T> = Result<T, Failure>;

fn refuse(message: impl Into<String>) -> Failure {
    Failure {
        status: 400,
        message: message.into(),
        class: None,
    }
}

fn bad_input(message: &str, post: bool) -> Failure {
    if post {
        let (status, message) = crate::acts::bad_request(message).expect_err("bad request");
        Failure {
            status,
            message,
            class: None,
        }
    } else {
        server_error(message)
    }
}

fn server_error(message: &str) -> Failure {
    let terms = careerbrew_setup::redaction::terms_from_env();
    let message = match terms {
        Ok(terms) => {
            careerbrew_policy::outputs::cut(&format!("server error: {message}"), 300, &terms)
        }
        Err(reason) => reason,
    };
    Failure {
        status: 500,
        message,
        class: None,
    }
}

fn storage_error(ctx: &Context, error: StoreError) -> Failure {
    match error {
        StoreError::Vault => Failure {
            class: Some("VaultError"),
            ..server_error(&format!("cannot decrypt a data file: the key at {} is not the one it was written with (fix: restore the key from your password manager)", ctx.key_file.display()))
        },
        _ => server_error("could not read or save profession data"),
    }
}

fn yaml(ctx: &Context, file: &str) -> ApiResult<Vec<(Canon, Canon)>> {
    match ctx
        .store()
        .read_yaml(&ctx.root.join(file), Canon::Map(Vec::new()), true)
        .map_err(|error| storage_error(ctx, error))?
    {
        Canon::Map(fields) => Ok(fields),
        _ => Err(server_error("profession input must be a mapping")),
    }
}

fn answer_me(inputs: &[(Canon, Canon)]) -> ApiResult<J> {
    let mut values = Vec::new();
    for key in view::WEB_INPUTS {
        if let Some(value) = search::get(inputs, key)
            .filter(|v| !matches!(v, Canon::Null) && **v != Canon::Str(String::new()))
        {
            values.push((
                *key,
                crate::acts::canon_j(value)
                    .ok_or_else(|| server_error("invalid profession input"))?,
            ));
        }
    }
    Ok(json::obj(values))
}

fn paths(ctx: &Context) -> ApiResult<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(ctx.root.join(FOLDER)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(server_error(&error.to_string())),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|error| server_error(&error.to_string()))?
            .path();
        if path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.ends_with(".json"))
        {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

fn json_input_error(raw: &[u8], error: &serde_json::Error, post: bool) -> Failure {
    let message = if error.to_string().starts_with("recursion limit exceeded") {
        "maximum recursion depth exceeded while decoding a JSON object".into()
    } else {
        crate::pyjson::loads(raw)
            .err()
            .unwrap_or_else(|| "invalid JSON".into())
    };
    bad_input(&message, post)
}

fn read(ctx: &Context, path: &Path, post: bool) -> ApiResult<Value> {
    let raw = ctx
        .store()
        .read_text(path, None, true)
        .map_err(|error| storage_error(ctx, error))?
        .unwrap_or_default();
    serde_json::from_str(&raw).map_err(|error| json_input_error(raw.as_bytes(), &error, post))
}

/// A malformed saved JSON document gets Python's read error without a handoff.
pub fn damaged_report(ctx: &Context) -> Option<String> {
    for path in paths(ctx).ok()? {
        let raw = ctx.store().read_text(&path, None, false).ok()??;
        if let Err(error) = crate::pyjson::loads(raw.as_bytes()) {
            return Some(server_error(&error).message);
        }
    }
    None
}

fn field_error(value: &Value, key: &str, post: bool) -> Failure {
    if value.is_object() {
        return bad_input(&format!("'{key}'"), post);
    }
    if value.is_array() || value.is_string() {
        return bad_input(
            if value.is_array() {
                "list indices must be integers or slices, not str"
            } else {
                "string indices must be integers, not 'str'"
            },
            post,
        );
    }
    let kind = if value.is_null() {
        "NoneType"
    } else if value.is_boolean() {
        "bool"
    } else if value.is_i64() {
        "int"
    } else {
        "float"
    };
    bad_input(&format!("'{kind}' object is not subscriptable"), post)
}

fn latest(
    ctx: &Context,
    paths: &[PathBuf],
    post: bool,
    replacement: Option<(&Path, &Value)>,
) -> ApiResult<Option<Value>> {
    let mut newest: Option<(&Path, Value)> = None;
    let read_path = |path: &Path| match replacement {
        Some((pending, value)) if path == pending => Ok(value.clone()),
        _ => read(ctx, path, post),
    };
    for path in paths
        .iter()
        .map(PathBuf::as_path)
        .chain(replacement.map(|(path, _)| path))
    {
        let value = read_path(path)?;
        let at = value
            .get("at")
            .ok_or_else(|| field_error(&value, "at", post))?;
        let at = at
            .as_str()
            .ok_or_else(|| bad_input("invalid profession report date", post))?;
        if newest.as_ref().is_none_or(|(old_path, old)| {
            let old_at = old["at"].as_str().unwrap();
            at > old_at || (at == old_at && path < *old_path)
        }) {
            newest = Some((path, value));
        }
    }
    if let Some(path) = paths
        .iter()
        .find(|path| path.file_stem().is_some_and(|stem| stem == "latest"))
    {
        return read_path(path).map(Some);
    }
    Ok(newest.map(|(_, value)| value))
}

fn report(value: &Value, post: bool) -> ApiResult<Report> {
    serde_json::from_value::<Report>(value.clone()).map_err(|error| {
        let detail = error.to_string();
        let message = detail
            .strip_prefix("missing field `")
            .and_then(|s| s.split('`').next())
            .map_or_else(
                || "invalid profession report".into(),
                |key| format!("'{key}'"),
            );
        bad_input(&message, post)
    })
}

pub fn request_fields(raw: &[u8]) -> ApiResult<Vec<(String, J)>> {
    serde_json::from_slice::<Value>(raw).map_err(|error| json_input_error(raw, &error, true))?;
    let Some(J::Obj(fields)) = std::str::from_utf8(raw).ok().and_then(crate::reads::parse) else {
        return Err(refuse("the request body must be a JSON object"));
    };
    Ok(fields)
}

fn response(me: J, value: Option<&Value>, post: bool) -> ApiResult<J> {
    let Some(value) = value else {
        return Ok(view::response(me, J::Null));
    };
    let report = report(value, post)?;
    let computed = compute::compute(&report).map_err(|message| bad_input(&message, post))?;
    let sample_order = value["samples"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    Ok(view::response(
        me,
        view::project(&report, &computed, &sample_order),
    ))
}

fn input_edits(fields: &[(String, J)]) -> ApiResult<Vec<(Canon, Option<Canon>)>> {
    let mut edits = Vec::new();
    for (key, value) in fields {
        if !view::WEB_INPUTS.contains(&key.as_str()) {
            return Err(refuse(format!(
                "use one of: {}",
                view::WEB_INPUTS.join(", ")
            )));
        }
        let text = py_text(value);
        let text = text.trim();
        let value = if text.is_empty() {
            None
        } else {
            Some(match key.as_str() {
                "education" => {
                    let level = text.to_lowercase();
                    if !rules::LEVELS.contains(&level.as_str()) {
                        return Err(refuse(format!(
                            "education must be one of: {}",
                            rules::LEVELS.join(", ")
                        )));
                    }
                    Canon::Str(level)
                }
                "currency" => {
                    let currency = text.to_uppercase();
                    if currency.len() != 3 || !currency.bytes().all(|c| c.is_ascii_uppercase()) {
                        return Err(refuse("currency must be a three-letter code, such as CAD"));
                    }
                    Canon::Str(currency)
                }
                _ => {
                    let number: f64 = text
                        .replace('_', "")
                        .parse()
                        .map_err(|_| refuse(format!("{key} must be a number")))?;
                    if !(0.0 < number && number < 100_000_000.0) {
                        return Err(refuse(format!("{key} must be above 0")));
                    }
                    Canon::Float(number)
                }
            })
        };
        edits.push((Canon::Str(key.clone()), value));
    }
    Ok(edits)
}

fn apply_inputs(input: &mut Vec<(Canon, Canon)>, edits: Vec<(Canon, Option<Canon>)>) {
    for (key, value) in edits {
        let previous = input.iter().position(|(name, _)| *name == key);
        match (previous, value) {
            (Some(index), Some(value)) => input[index].1 = value,
            (None, Some(value)) => input.push((key, value)),
            (Some(index), None) => {
                input.remove(index);
            }
            (None, None) => {}
        }
    }
}

fn private_inputs(ctx: &Context, input: &[(Canon, Canon)]) -> ApiResult<Value> {
    let profile = yaml(ctx, "profile.yaml")?;
    let preferences = yaml(ctx, "jobs/preferences-2027.yaml")?;
    let settings = ctx
        .store()
        .read_json(
            &ctx.root.join("jobs/search.json"),
            Canon::Map(Vec::new()),
            true,
        )
        .map_err(|error| storage_error(ctx, error))?;
    let settings = match &settings {
        Canon::Map(fields) => fields.as_slice(),
        _ => &[],
    };
    let hours = search::get(settings, "hours_per_week")
        .and_then(number)
        .filter(|x| x.is_finite() && *x > 0.0)
        .unwrap_or(search::HOURS_PER_WEEK);
    let mut out = json!({"hours_application": 2.0, "weeks": 26.0, "hours_week": hours});
    let mut origin = json!({"hours_application": "assumption", "weeks": "assumption", "hours_week": "job-search settings"});
    if search::get(input, "current_total").is_none() {
        if let Some(pay) = search::get(&preferences, "current_pay_cad_year") {
            let values = match pay {
                Canon::List(items) => items.as_slice(),
                _ => std::slice::from_ref(pay),
            };
            let dollars = values
                .iter()
                .map(|x| match x {
                    Canon::Float(_) | Canon::Int(_) => number(x),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>();
            if let Some(dollars) = dollars.filter(|d| !d.is_empty()) {
                out["current_total"] = json!(dollars.iter().sum::<f64>() / dollars.len() as f64);
                out["current_total_currency"] = json!("CAD");
                origin["current_total"] = json!("job preferences");
            }
        }
    }
    for key in [
        "current_base",
        "current_total",
        "pay_floor",
        "hours_week",
        "hours_application",
        "weeks",
        "education",
        "currency",
        "country",
        "place",
    ] {
        if let Some(value) = search::get(input, key)
            .filter(|v| !matches!(v, Canon::Null) && **v != Canon::Str(String::new()))
        {
            let value = crate::acts::canon_j(value)
                .ok_or_else(|| server_error("invalid profession input"))?;
            out[key] = serde_json::from_str(&json::dumps(&value))
                .map_err(|_| server_error("invalid profession input"))?;
            origin[key] = json!("jobs/profession.yaml");
        }
    }
    let mut skills: Vec<_> = match search::get(&profile, "skills") {
        Some(Canon::Map(fields)) => fields
            .iter()
            .filter_map(|(key, _)| crate::acts::canon_j(key).map(|j| py_text(&j)))
            .collect(),
        Some(Canon::List(items)) => items
            .iter()
            .filter_map(|key| crate::acts::canon_j(key).map(|j| py_text(&j)))
            .collect(),
        _ => Vec::new(),
    };
    skills.sort();
    out["skills"] = json!(skills);
    let mut baseline = None;
    if let Some(Canon::Map(fields)) = search::get(settings, "baseline_funnel") {
        let counts: Option<Vec<i64>> = search::FUNNEL
            .iter()
            .map(|k| match search::get(fields, k) {
                Some(Canon::Int(n)) => n.to_string().parse().ok(),
                _ => None,
            })
            .collect();
        baseline =
            counts.filter(|counts| counts.windows(2).all(|w| w[0] >= w[1]) && counts[3] >= 0);
    }
    let counts = match baseline {
        Some(counts) => counts,
        None => funnel(ctx)?.to_vec(),
    };
    out["funnel"] = Value::Object(
        search::FUNNEL
            .iter()
            .zip(counts)
            .map(|(k, v)| ((*k).into(), json!(v)))
            .collect(),
    );
    out["origin"] = origin;
    Ok(out)
}

fn number(value: &Canon) -> Option<f64> {
    match value {
        Canon::Float(n) => Some(*n),
        Canon::Int(n) => n.to_string().parse().ok(),
        Canon::Str(text) => text.trim().parse().ok(),
        Canon::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }
}

fn funnel(ctx: &Context) -> ApiResult<[i64; 4]> {
    let error = || server_error("could not read the job application history");
    let io = search::Io {
        ctx,
        root: ctx.root.clone(),
    };
    let mut apps = search::applications_utf8(&io).ok_or_else(error)?;
    let reports = career_ops::report_files_utf8(&ctx.root).ok_or_else(error)?;
    for row in career_ops::tracker_stages_utf8(&ctx.root, &reports).ok_or_else(error)? {
        apps.push(search::App {
            company: career_ops::company_key(&row.company),
            stage: Some(row.stage),
            day: search::local_day(&ctx.root, Some(&Canon::Str(row.at))).flatten(),
        });
    }
    Ok(search::funnel(&apps, None, None))
}

fn py_text(value: &J) -> String {
    match value {
        J::Str(text) => text.clone(),
        J::Null => "None".into(),
        J::Bool(true) => "True".into(),
        J::Bool(false) => "False".into(),
        _ => json::dumps(value),
    }
}

fn field<'a>(body: &'a [(String, J)], key: &str) -> Option<&'a J> {
    body.iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

fn truthy(value: &J) -> bool {
    match value {
        J::Null => false,
        J::Bool(b) => *b,
        J::Str(s) => !s.is_empty(),
        J::List(items) => !items.is_empty(),
        J::Obj(items) => !items.is_empty(),
        J::Int(n) => *n != 0,
        J::Num(n) => n.parse::<f64>() != Ok(0.0),
        J::Raw(raw) => crate::reads::parse(raw).as_ref().is_some_and(truthy),
    }
}

fn text(body: &[(String, J)], key: &str, default: &str) -> String {
    field(body, key)
        .filter(|v| truthy(v))
        .map_or_else(|| default.into(), py_text)
}

fn mapping<'a>(body: &'a [(String, J)], name: &str) -> ApiResult<&'a [(String, J)]> {
    match field(body, name).filter(|v| truthy(v)) {
        Some(J::Obj(items)) => Ok(items),
        Some(_) => Err(bad_input(&format!("{name} must be a mapping"), true)),
        None => Ok(&[]),
    }
}

/// Check the outgoing search words before any source reader can start.
pub(crate) fn query_refusal(ctx: &Context, body: &[(String, J)]) -> Option<Failure> {
    let from = text(body, "from", "");
    let to = text(body, "to", "");
    let country = text(body, "country", "CA").to_uppercase();
    let place = text(body, "place", "any").to_lowercase();
    if from.trim().is_empty()
        || to.trim().is_empty()
        || rules::country(&country).is_none()
        || !rules::PLACES.contains(&place.as_str())
        || input_edits(mapping(body, "me").ok()?).is_err()
    {
        return None;
    }
    let words = search_meanings(body).ok()?;
    let terms = careerbrew_feed::sources::redaction_terms(&ctx.root).ok()?;
    let search = std::iter::once(from)
        .chain(std::iter::once(to))
        .chain(words)
        .collect::<Vec<_>>()
        .join("\n");
    careerbrew_policy::assert_clean(
        &careerbrew_policy::Rules::python(),
        &search,
        "a public job search",
        &terms,
    )
    .err()
    .map(|_| refuse("blocked: the public job search contains a sensitive term"))
}

fn search_meanings(body: &[(String, J)]) -> ApiResult<Vec<String>> {
    Ok(match field(body, "meanings").filter(|v| truthy(v)) {
        Some(J::List(items)) => items.iter().map(py_text).collect(),
        Some(J::Obj(items)) => items.iter().map(|(key, _)| key.clone()).collect(),
        Some(J::Str(items)) => items.chars().map(|c| c.to_string()).collect(),
        Some(_) => return Err(bad_input("meanings must be iterable", true)),
        None => Vec::new(),
    })
}

type InputEdits = Vec<(Canon, Option<Canon>)>;

fn checked_inputs(body: &[(String, J)]) -> ApiResult<(InputEdits, Value)> {
    let edits = input_edits(mapping(body, "me")?)?;
    let from = text(body, "from", "");
    let to = text(body, "to", "");
    let country = text(body, "country", "CA").to_uppercase();
    let place = text(body, "place", "any").to_lowercase();
    if rules::country(&country).is_none() {
        return Err(refuse(format!(
            "country must be one of: {}",
            rules::countries()
                .iter()
                .map(|c| c.code)
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    if !rules::PLACES.contains(&place.as_str()) {
        return Err(refuse(format!(
            "place must be one of: {}",
            rules::PLACES.join(", ")
        )));
    }
    if from.trim().is_empty() || to.trim().is_empty() {
        return Err(refuse("name both professions"));
    }
    let meanings = search_meanings(body)?;
    let fresh = field(body, "fresh").is_some_and(truthy);
    // Only public search fields cross this boundary. No private report or input
    // values are in the request or in the reader's response.
    let request = json!([from, to, country, place, meanings, fresh]);
    Ok((edits, request))
}

pub fn check(ctx: &Context, python: &Path, body: &[(String, J)]) -> ApiResult<J> {
    let (edits, request) = checked_inputs(body)?;
    let report = public_facts(ctx, python, &request)?;
    save_check(ctx, edits, report).map(|(_, answer)| answer)
}

pub(crate) fn check_native(
    ctx: &Context,
    repo: &Path,
    body: &[(String, J)],
) -> Option<ApiResult<J>> {
    Some(check_saved(ctx, repo, body)?.map(|(_, answer)| answer))
}

/// `check_native`, which also names the saved report.
fn check_saved(ctx: &Context, repo: &Path, body: &[(String, J)]) -> Option<ApiResult<(String, J)>> {
    check_saved_with(ctx, body, |request| {
        public::collect(ctx, repo, request, |reader, input, limit| {
            let start = std::time::Instant::now();
            (
                careerbrew_sources::transport::read_tool_input(reader, input, limit),
                start.elapsed(),
            )
        })
    })
}

fn check_saved_with(
    ctx: &Context,
    body: &[(String, J)],
    collect: impl FnOnce(&Value) -> Option<ApiResult<public::Read>>,
) -> Option<ApiResult<(String, J)>> {
    let (edits, request) = match checked_inputs(body) {
        Ok(parsed) => parsed,
        Err(error) => return Some(Err(error)),
    };
    let read = match collect(&request)? {
        Ok(read) => read,
        Err(error) => return Some(Err(error)),
    };
    if read.save_caches(ctx).is_none() {
        return Some(Err(server_error("could not save the public source cache")));
    }
    Some(save_check(ctx, edits, read.report))
}

/// Saves the report: its id and the page's answer.
fn save_check(ctx: &Context, edits: InputEdits, mut value: Value) -> ApiResult<(String, J)> {
    let folder = ctx.root.join(FOLDER);
    let inputs_path = ctx.root.join(INPUTS);
    lock::with_lock(&inputs_path, || {
        let mut inputs = yaml(ctx, INPUTS)?;
        let write_inputs = !edits.is_empty();
        apply_inputs(&mut inputs, edits);
        value["private"] = private_inputs(ctx, &inputs)?;
        let _marks = crate::profession_views::MARKS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        lock::with_exact_lock(&folder.join(".reports.lock"), || {
            finish_check(ctx, &folder, &inputs_path, inputs, write_inputs, value)
        })
        .map_err(|error| server_error(&error.to_string()))?
    })
    .map_err(|error| server_error(&error.to_string()))?
}

fn finish_check(
    ctx: &Context,
    folder: &Path,
    inputs_path: &Path,
    inputs: Vec<(Canon, Canon)>,
    write_inputs: bool,
    mut value: Value,
) -> ApiResult<(String, J)> {
    let new = report(&value, true)?;
    new.validate().map_err(|error| bad_input(error, true))?;
    let report_path = report_path(folder, &new.id)?;
    let country = rules::country(&new.question.country).unwrap();
    let seed = new
        .id
        .rsplit_once('-')
        .ok_or_else(|| server_error("invalid profession report id"))?
        .1;
    let all = paths(ctx)?;
    let mut kept = IndexMap::new();
    for path in all.iter().filter(|p| {
        p.file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.ends_with(seed))
    }) {
        let older = read(ctx, path, true)?;
        let previous = report(&older, true)?;
        compute::compute(&previous).map_err(|message| bad_input(&message, true))?;
        for entry in older["labels"].as_array().into_iter().flatten() {
            let [rule, id, claim, label] = serde_json::from_value::<[String; 4]>(entry.clone())
                .map_err(|_| bad_input("invalid saved profession label", true))?;
            kept.insert((rule, id, claim), label);
        }
        let old_country = rules::country(&previous.question.country).unwrap();
        for (rule, rows) in &previous.samples {
            for row in rows {
                let key = (
                    rule.clone(),
                    row.row.id.clone(),
                    view::claim(rule, &row.row, old_country),
                );
                // Reports are read oldest first: an empty label of a later
                // one means that you cleared it.
                if row.label.is_empty() {
                    kept.shift_remove(&key);
                } else {
                    kept.insert(key, row.label.clone());
                }
            }
        }
    }
    value["labels"] = json!(kept
        .iter()
        .map(|((rule, id, claim), label)| [rule, id, claim, label])
        .collect::<Vec<_>>());
    for (rule, rows) in &new.samples {
        let raw = value["samples"][rule].as_array_mut().unwrap();
        for (sample, item) in rows.iter().zip(raw) {
            let key = (
                rule.clone(),
                sample.row.id.clone(),
                view::claim(rule, &sample.row, country),
            );
            item["label"] = json!(kept.get(&key).map_or("", String::as_str));
        }
    }
    // Choose and compute the response before either record is written.
    let visible = latest(ctx, &all, true, Some((&report_path, &value)))?;
    let answer = response(answer_me(&inputs)?, visible.as_ref(), true)?;
    let inputs = write_inputs.then_some((inputs_path, inputs));
    let id = new.id.clone();
    save(ctx, folder, value, inputs)?;
    Ok((id, answer))
}

fn report_path(folder: &Path, id: &str) -> ApiResult<PathBuf> {
    if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') {
        return Err(server_error("invalid profession report id"));
    }
    Ok(folder.join(format!("{id}.json")))
}

fn save(
    ctx: &Context,
    folder: &Path,
    mut value: Value,
    inputs: Option<(&Path, Vec<(Canon, Canon)>)>,
) -> ApiResult<()> {
    let report = report(&value, true)?;
    let computed = compute::compute(&report).map_err(|message| bad_input(&message, true))?;
    let path = report_path(folder, &report.id)?;
    value["result"] = computed.stored_result();
    // `store.write_json`'s bytes: non-ASCII text is escaped.
    let stored =
        careerbrew_vault::json_yaml::json_write(&careerbrew_setup::value::to_canon(&value))
            .map_err(|_| server_error("invalid profession report"))?;
    let store = ctx.store();
    match inputs {
        Some((input_path, inputs)) => {
            store.write_text_and_yaml((&path, &stored), (input_path, &Canon::Map(inputs)))
        }
        None => store.write_text(&path, &stored),
    }
    .map_err(|error| storage_error(ctx, error))?;
    crate::server::emit(
        &ctx.root,
        "jobs.profession",
        vec![
            ("action", Canon::Str("save".into())),
            ("rows", Canon::Int(report.rows.len().into())),
            (
                "meanings",
                Canon::Int(report.question.meanings.len().into()),
            ),
            (
                "checked",
                Canon::Int(
                    computed
                        .checks
                        .values()
                        .filter(|c| c.status == "checked")
                        .count()
                        .into(),
                ),
            ),
            ("rules", Canon::Int(computed.checks.len().into())),
        ],
    );
    Ok(())
}

/// The script a check hands to Python. Public for its recorded test.
pub const SOURCE_READER: &str = r#"
import json, sys
from careerbrew import privacy, vault
from careerbrew.jobs import career_ops, profession
try:
    result = {"report": profession.collect(*json.load(sys.stdin))}
except privacy.PrivacyError:
    result = {"error": "privacy"}
except vault.VaultError:
    result = {"error": "vault"}
except profession.ProfessionError as exc:
    result = {"error": str(exc)}
except career_ops.CareerOpsError as exc:
    result = {"error": str(exc)}
json.dump(result, sys.stdout, allow_nan=False)
"#;

fn public_facts(ctx: &Context, python: &Path, request: &Value) -> ApiResult<Value> {
    let error = || Failure {
        status: 502,
        message: "the public profession source reader could not finish".into(),
        class: None,
    };
    let mut child = Command::new(python)
        .args(["-c", SOURCE_READER])
        .env("CAREERBREW_HOME", &ctx.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| error())?;
    if child
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes())
        .is_err()
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error());
    }
    let output = child.wait_with_output().map_err(|_| error())?;
    if !output.status.success() {
        return Err(error());
    }
    let mut reply: Map<String, Value> =
        serde_json::from_slice(&output.stdout).map_err(|_| error())?;
    if let Some(message) = reply.get("error").and_then(Value::as_str) {
        if message == "vault" {
            return Err(storage_error(ctx, StoreError::Vault));
        }
        return Err(refuse(match message {
            "privacy" => "blocked: the public job search contains a sensitive term",
            "give 1 to 5 meanings, each with a name"
            | "two meanings have the same name"
            | "use a valid O*NET 31.1 occupation code"
            | "career-ops is not installed; run `careerbrew ops install`"
            | "no job source could be read, so nothing was saved; check the network and try again" => message,
            _ if posting_reader_failure(message) => message,
            _ => "the public profession source reader could not finish",
        }));
    }
    reply
        .remove("report")
        .filter(Value::is_object)
        .ok_or_else(error)
}

/// These two bridge errors contain only a timeout or an exit status.
fn posting_reader_failure(message: &str) -> bool {
    message
        .strip_prefix("the posting reader took more than ")
        .and_then(|text| {
            text.strip_suffix(" minutes; ask about fewer meanings, or try again later")
        })
        .is_some_and(|minutes| minutes.parse::<u32>().is_ok())
        || message
            .strip_prefix("the posting reader stopped with exit code ")
            .is_some_and(|code| code.parse::<i32>().is_ok())
}
