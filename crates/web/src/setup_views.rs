//! `GET /api/setup` (#1280): the machine role, the installed plugins, their
//! merged policy and the state of each connector, through the libraries the
//! `machine`, `plugin` and `connectors` commands use.
//!
//! The answer has plugin and data-folder private terms redacted. When a term
//! source cannot be read the answer is an error that names it: nothing is
//! sent unredacted.
//!
//! None forwards to the Python handler: a shape this view does not serve, or
//! an input it cannot read (Python then gives its own status and body). A
//! forwarded request writes no event here.

use crate::json::{self, J};
use crate::reads::Answer;
use careerbrew_setup::plugins;
use careerbrew_sources::connectors;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// `value` with every private term replaced in every text it holds.
fn redacted(value: J, terms: &[String]) -> J {
    match value {
        J::Str(text) => J::Str(careerbrew_policy::redact(&text, terms)),
        J::List(items) => J::List(items.into_iter().map(|v| redacted(v, terms)).collect()),
        J::Obj(fields) => J::Obj(
            fields
                .into_iter()
                .map(|(k, v)| (careerbrew_policy::redact(&k, terms), redacted(v, terms)))
                .collect(),
        ),
        other => other,
    }
}

pub fn setup(ctx: &Context) -> Option<Answer> {
    // The view first: a damaged file it reads is Python's answer to give.
    let (body, missing) = view(ctx)?;
    match careerbrew_setup::redaction::terms_or_reason(&ctx.root) {
        Err(reason) => Some(Err((500, format!("server error: {reason}")))),
        Ok(terms) => {
            for kind in missing {
                crate::server::emit(
                    &ctx.root,
                    "secret.missing",
                    vec![("source_kind", Canon::Str(kind))],
                );
            }
            Some(Ok(redacted(body, &terms)))
        }
    }
}

fn to_j(value: &Value) -> Option<J> {
    crate::views::canon_to_j(&careerbrew_setup::value::to_canon(value))
}

/// The rows of `key` in one data or plugin file; a file that is not there or
/// is empty has none.
fn rows(ctx: &Context, path: &Path, key: &str) -> Option<Vec<Value>> {
    if path.symlink_metadata().is_err() {
        return Some(Vec::new());
    }
    let doc = ctx.store().read_yaml(path, Canon::Null, false).ok()?;
    match careerbrew_setup::value::from_canon(&doc) {
        Value::Null => Some(Vec::new()),
        Value::Object(map) => match map.get(key) {
            None => Some(Vec::new()),
            Some(Value::Array(items)) if items.iter().all(Value::is_object) => Some(items.clone()),
            Some(_) => None,
        },
        _ => None,
    }
}

/// `evidence.sources_list()`: the owner's sources, then each plugin's.
fn sources(ctx: &Context, repo: &Path) -> Option<Vec<Value>> {
    let mine = |mut row: Value, origin: &str| {
        row["origin"] = json!(origin);
        row
    };
    let mut out = Vec::new();
    for (file, key) in [
        ("work/sources.yaml", "sources"),
        ("work/connectors.yaml", "connectors"),
    ] {
        out.extend(
            rows(ctx, &ctx.root.join(file), key)?
                .into_iter()
                .map(|row| mine(row, "user")),
        );
    }
    let files: Vec<(String, PathBuf)> =
        careerbrew_tutor::engine::resources(&ctx.root, repo, "evidence_sources").ok()?;
    for (origin, path) in files {
        for key in ["sources", "connectors"] {
            out.extend(
                rows(ctx, &path, key)?
                    .into_iter()
                    .map(|row| mine(row, &origin)),
            );
        }
    }
    Some(out)
}

/// None for an entry without a key Python reads: it answers 500.
fn plugin_row(plugin: &plugins::Installed) -> Option<Value> {
    let mut provides = plugin.manifest["provides"]
        .as_object()
        .map(|map| map.keys().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    provides.sort();
    let entry = plugin.entry.as_object()?;
    Some(json!({
        "name": entry.get("name")?,
        "version": entry.get("version")?,
        "extends": entry.get("extends"),
        "exec": entry.get("exec_allowed")?,
        "provides": provides,
    }))
}

/// The answer, and the kind of each secret that did not resolve.
fn view(ctx: &Context) -> Option<(J, Vec<String>)> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let repo = std::env::var_os("CAREERBREW_NATIVE_REPO").map_or(repo, PathBuf::from);
    let installed = plugins::installed().ok()?;
    let policy = plugins::effective_policy().ok()?;
    let allowed = match &policy["secret_backends"] {
        Value::Null => None,
        Value::Array(items) => Some(
            items
                .iter()
                .map(|item| item.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()?,
        ),
        _ => return None,
    };
    let reconnect = {
        let path = ctx.root.join("work/outlook-auth.json");
        path.symlink_metadata().is_ok()
            && careerbrew_setup::value::from_canon(
                &ctx.store().read_json(&path, Canon::Null, false).ok()?,
            )["reconnect"]
                == json!(true)
    };
    let unresolved = std::cell::RefCell::new(Vec::new());
    let missing = |kind: &str| unresolved.borrow_mut().push(kind.to_owned());
    let secrets = connectors::MachineSecrets {
        allowed,
        missing: &missing,
    };
    let mut states = Vec::new();
    for source in sources(ctx, &repo)? {
        if source["kind"].as_str().is_some_and(connectors::is_kind) {
            states.push(to_j(
                &connectors::status_with(&source, &secrets, reconnect).ok()?,
            )?);
        }
    }
    let body = json::obj(vec![
        (
            "role",
            json::s(careerbrew_setup::machine::role().ok()?.as_str()),
        ),
        (
            "plugins",
            J::List(
                installed
                    .iter()
                    .map(|plugin| to_j(&plugin_row(plugin)?))
                    .collect::<Option<Vec<_>>>()?,
            ),
        ),
        ("policy", to_j(&policy)?),
        ("connectors", J::List(states)),
    ]);
    Some((body, unresolved.take()))
}
