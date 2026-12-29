//! Component port of plugin validation, policy, lifecycle and command sources.

use crate::value;
use crate::{context, inside, resolved, Result, SetupError};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

pub const MANIFEST: &str = "careerbrew-plugin.yaml";
pub const RESOURCE_KINDS: &[&str] = &[
    "ladders",
    "job_sources",
    "rules",
    "prompts",
    "skills",
    "evidence_sources",
    "knowledge",
    "rubrics",
    "commands",
    "proofs",
    "checks",
];
const LIST_POLICY: &[&str] = &[
    "allowed_routes",
    "allowed_connectors",
    "allowed_hosts",
    "secret_backends",
    "backup_targets",
];
const BOOL_POLICY: &[&str] = &[
    "agent_may_read_business",
    "require_encrypted_backup",
    "public_metrics",
];
const EXPORT_LEVELS: &[&str] = &["none", "aggregates", "redacted", "full"];
/// `policy.telemetry_sink` (issue #282): a plugin may send usage counts to its own log
/// system instead of PostHog. The base repository never holds a company host or token.
const SINK_KINDS: &[&str] = &["posthog", "splunk-hec", "file", "off"];
const SINK_CONSENT: &[&str] = &["ask", "managed"];
const SINK_FIELDS: &[&str] = &[
    "kind",
    "url",
    "token",
    "index",
    "sourcetype",
    "consent",
    "error_logs",
    "path",
];
const SINK_TARGET_FIELDS: &[&str] = &["url", "token", "index", "sourcetype"];

fn error(message: impl Into<String>) -> SetupError {
    SetupError::plugin(message)
}

fn valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    (2..=40).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
}

fn string_list(value: &Value) -> bool {
    value
        .as_array()
        .is_some_and(|items| items.iter().all(Value::is_string))
}

fn version_tuple(text: &str) -> Vec<u64> {
    let mut parts = Vec::new();
    let mut current = String::new();
    for character in text.chars() {
        if character.is_ascii_digit() {
            current.push(character);
        } else if !current.is_empty() {
            parts.push(current.parse().unwrap_or(0));
            current.clear();
        }
        if parts.len() == 3 {
            break;
        }
    }
    if !current.is_empty() && parts.len() < 3 {
        parts.push(current.parse().unwrap_or(0));
    }
    parts
}

fn has_parent(path: &Path) -> bool {
    path.components()
        .any(|part| matches!(part, Component::ParentDir))
}

/// A secret reference, never a literal: `secrets.resolve`'s three schemes.
fn secret_reference(value: &str) -> bool {
    ["keychain:", "op://", "env:"]
        .iter()
        .any(|prefix| value.starts_with(prefix))
}

/// The host of an http(s) URL, or "" when the URL does not parse as one.
fn url_host(url: &str) -> Option<(String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = if let Some(inner) = authority.strip_prefix('[') {
        inner.split(']').next().unwrap_or("").to_owned()
    } else {
        authority
            .rsplit_once(':')
            .map_or(authority, |(host, _)| host)
            .to_owned()
    };
    (!host.is_empty()).then_some((scheme.to_owned(), host))
}

/// `policy.telemetry_sink` decision (issue #282): shape, then per-kind rules. An invalid
/// block refuses the install; every message names the field, never a token value.
pub fn check_telemetry_sink(policy: &Map<String, Value>) -> Result<()> {
    let Some(sink) = policy.get("telemetry_sink") else {
        return Ok(());
    };
    let block = sink
        .as_object()
        .ok_or_else(|| error("policy.telemetry_sink must be a mapping"))?;
    for key in block.keys() {
        if !SINK_FIELDS.contains(&key.as_str()) {
            return Err(error(format!(
                "policy.telemetry_sink.{key} is not a known field"
            )));
        }
    }
    let kind = block
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !SINK_KINDS.contains(&kind) {
        return Err(error(
            "policy.telemetry_sink.kind must be one of posthog, splunk-hec, file or off",
        ));
    }
    for field in ["url", "token", "index", "sourcetype", "consent", "path"] {
        if block.contains_key(field) && !block[field].is_string() {
            return Err(error(format!(
                "policy.telemetry_sink.{field} must be a string"
            )));
        }
    }
    if block.contains_key("error_logs") && !block["error_logs"].is_boolean() {
        return Err(error(
            "policy.telemetry_sink.error_logs must be true or false",
        ));
    }
    let consent = block
        .get("consent")
        .and_then(Value::as_str)
        .unwrap_or("ask");
    if !SINK_CONSENT.contains(&consent) {
        return Err(error(
            "policy.telemetry_sink.consent must be ask or managed",
        ));
    }
    let targeted = kind == "splunk-hec";
    if !targeted {
        for field in SINK_TARGET_FIELDS {
            if block.contains_key(*field) {
                return Err(error(format!(
                    "policy.telemetry_sink.{field} is allowed only for splunk-hec"
                )));
            }
        }
    }
    if consent == "managed" && !targeted && kind != "file" {
        return Err(error(
            "policy.telemetry_sink.consent managed is allowed only for splunk-hec and file",
        ));
    }
    if kind == "file" {
        let path = block
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let named = (path.starts_with('/') || path.starts_with("~/"))
            && path.ends_with(".jsonl")
            && !path.ends_with("/.jsonl")
            && !has_parent(Path::new(path));
        if !named {
            return Err(error(
                "policy.telemetry_sink.path must be a .jsonl file, absolute or under ~/, without ..",
            ));
        }
    } else if block.contains_key("path") {
        return Err(error("policy.telemetry_sink.path is allowed only for file"));
    }
    if block.get("error_logs") == Some(&Value::Bool(true)) && !targeted {
        return Err(error(
            "policy.telemetry_sink.error_logs true is allowed only for splunk-hec",
        ));
    }
    if targeted {
        let url = block.get("url").and_then(Value::as_str).unwrap_or_default();
        if url.is_empty() {
            return Err(error(
                "policy.telemetry_sink.url is required for splunk-hec",
            ));
        }
        let authority = url
            .split_once("://")
            .and_then(|(_, rest)| rest.split('/').next())
            .unwrap_or("");
        if authority.contains('@') || url.contains(['?', '#']) {
            return Err(error(
                "policy.telemetry_sink.url may not contain user information, a query, or a fragment",
            ));
        }
        let Some((scheme, host)) = url_host(url) else {
            return Err(error("policy.telemetry_sink.url must be an http(s) URL"));
        };
        let loopback = matches!(host.as_str(), "127.0.0.1" | "localhost");
        if scheme != "https" && !(scheme == "http" && loopback) {
            return Err(error(
                "policy.telemetry_sink.url must use https (plain http only for 127.0.0.1 or localhost)",
            ));
        }
        let token = block
            .get("token")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if token.is_empty() {
            return Err(error(
                "policy.telemetry_sink.token is required for splunk-hec",
            ));
        }
        if !secret_reference(token) {
            return Err(error(
                "policy.telemetry_sink.token must be a secret reference (keychain:, op:// or env:), never a literal",
            ));
        }
    }
    Ok(())
}

fn check_shapes(data: &Value, terms_inside: bool) -> Result<()> {
    let map = data.as_object().ok_or_else(|| error("manifest shape"))?;
    if let Some(required) = map.get("requires").filter(|v| !v.is_null()) {
        let text = match required {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            _ => String::new(),
        };
        let empty_literal = matches!(required, Value::String(value) if value.is_empty());
        if !empty_literal
            && (!text.bytes().any(|byte| byte.is_ascii_digit())
                || text.chars().any(|c| c.is_numeric() && !c.is_ascii()))
        {
            return Err(error(
                "requires must name a version with ASCII digits, e.g. >=0.1.0",
            ));
        }
    }
    if map
        .get("provides")
        .is_some_and(|v| !v.is_null() && !v.is_object())
    {
        return Err(error(
            "provides must be a mapping of resource kind to paths",
        ));
    }
    if let Some(policy) = map.get("policy").and_then(Value::as_object) {
        for key in LIST_POLICY {
            if policy.contains_key(*key) && !string_list(&policy[*key]) {
                return Err(error(format!("policy.{key} must be a list of strings")));
            }
        }
        for key in BOOL_POLICY {
            if policy.contains_key(*key) && !policy[*key].is_boolean() {
                return Err(error(format!("policy.{key} must be true or false")));
            }
        }
        if policy.get("export_to_personal").is_some_and(|level| {
            !level
                .as_str()
                .is_some_and(|level| EXPORT_LEVELS.contains(&level))
        }) {
            return Err(error(
                "policy.export_to_personal must be one of ['none', 'aggregates', 'redacted', 'full']",
            ));
        }
    }
    if let Some(terms) = map.get("sensitive_terms").filter(|v| !v.is_null()) {
        let path = terms.as_str().map(Path::new);
        if !terms_inside
            || path.is_none_or(|path| {
                path.as_os_str().is_empty() || path.is_absolute() || has_parent(path)
            })
        {
            return Err(error(
                "sensitive_terms must be a relative file path inside the plugin folder",
            ));
        }
    }
    if let Some(detect) = map.get("detect").filter(|v| !v.is_null()) {
        let detect = detect
            .as_object()
            .ok_or_else(|| error("detect must be a mapping with env and paths lists"))?;
        for key in ["env", "paths"] {
            if detect.contains_key(key) && !string_list(&detect[key]) {
                return Err(error(format!("detect.{key} must be a list of strings")));
            }
        }
    }
    Ok(())
}

/// Pure manifest decision over the supplied filesystem facts.
pub fn validate_manifest_data(
    data: &Value,
    facts: &Value,
    version: &str,
    step_error: &dyn Fn(Option<&Value>, &str) -> Option<String>,
) -> Result<Value> {
    let map = data
        .as_object()
        .ok_or_else(|| error("careerbrew-plugin.yaml must be a mapping"))?;
    let name = map.get("name").and_then(Value::as_str).unwrap_or("");
    if !valid_name(name) {
        return Err(error(
            "plugin name must match ^[a-z][a-z0-9-]{1,39}$ (fix: set `name:` in the manifest)",
        ));
    }
    if !map.contains_key("version") {
        return Err(error("plugin manifest needs `version:`"));
    }
    check_shapes(data, value::bool_value(value::get(facts, "terms_inside")))?;
    let required = value::text(map.get("requires"))
        .trim_start_matches(['>', '=', ' '])
        .to_owned();
    if !required.is_empty() && version_tuple(version) < version_tuple(&required) {
        return Err(error(format!(
            "plugin needs careerbrew >= {required}; this is {version} (fix: update careerbrew)"
        )));
    }
    if let Some(links) = value::get(facts, "symlinks").and_then(Value::as_array) {
        if let Some(link) = links.first().and_then(Value::as_str) {
            return Err(error(format!(
                "plugin contains a symlink ({link}); plugins must be plain files"
            )));
        }
    }
    let empty = json!({});
    let provides = map.get("provides").and_then(Value::as_object);
    if let Some(provides) = provides {
        let mut unknown = provides
            .keys()
            .filter(|kind| !RESOURCE_KINDS.contains(&kind.as_str()))
            .collect::<Vec<_>>();
        unknown.sort();
        if !unknown.is_empty() {
            let list = |items: &[&str]| {
                let quoted = items
                    .iter()
                    .map(|item| format!("'{item}'"))
                    .collect::<Vec<_>>();
                format!("[{}]", quoted.join(", "))
            };
            let unknown = unknown.iter().map(|kind| kind.as_str()).collect::<Vec<_>>();
            return Err(error(format!(
                "unknown provides keys: {}; allowed: {}",
                list(&unknown),
                list(RESOURCE_KINDS)
            )));
        }
        for (kind, paths) in provides {
            for item in value::strings(Some(paths)) {
                let fact = value::get(facts, "provides")
                    .and_then(Value::as_object)
                    .and_then(|items| items.get(&item))
                    .unwrap_or(&empty);
                let path = Path::new(&item);
                if path.is_absolute()
                    || has_parent(path)
                    || !value::bool_value(value::get(fact, "inside"))
                {
                    return Err(error(format!(
                        "provides.{kind} escapes the plugin folder: {item}"
                    )));
                }
                if !value::bool_value(value::get(fact, "exists")) {
                    return Err(error(format!(
                        "provides.{kind} points to a missing path: {item}"
                    )));
                }
            }
        }
    }
    if map
        .get("policy")
        .is_some_and(|v| !v.is_null() && !v.is_object())
    {
        return Err(error("policy must be a mapping"));
    }
    if let Some(policy) = map.get("policy").and_then(Value::as_object) {
        check_telemetry_sink(policy)?;
    }
    if map.get("connector_defaults").is_some_and(|defaults| {
        !defaults.is_null()
            && (defaults.as_object().is_none()
                || defaults
                    .as_object()
                    .is_some_and(|items| items.values().any(|item| !item.is_object())))
    }) {
        return Err(error(
            "connector_defaults maps a connector kind to its fields, e.g. {jira: {base_url: ...}}",
        ));
    }
    if map.get("agent_reads").is_some_and(|reads| {
        !reads.is_null()
            && reads
                .as_array()
                .is_none_or(|items| items.iter().any(|item| !item.is_string()))
    }) {
        return Err(error(
            "agent_reads is a list of connector kinds the agent reads itself, e.g. [slack, gdocs]",
        ));
    }
    const LIVE_SHAPE: &str = "live maps sources and team to files in the plugin, e.g. {sources: live/sources.yaml, team: live/team.yaml}";
    if let Some(live) = map.get("live").filter(|v| !v.is_null()) {
        let live = live.as_object().ok_or_else(|| error(LIVE_SHAPE))?;
        if live
            .keys()
            .any(|key| !matches!(key.as_str(), "sources" | "team"))
        {
            return Err(error(LIVE_SHAPE));
        }
        for (key, rel) in live {
            let rel = value::text(Some(rel));
            let fact = value::get(facts, "live")
                .and_then(Value::as_object)
                .and_then(|items| items.get(&rel))
                .unwrap_or(&empty);
            if Path::new(&rel).is_absolute()
                || !value::bool_value(value::get(fact, "inside"))
                || !value::bool_value(value::get(fact, "is_file"))
            {
                return Err(error(format!(
                    "live.{key} must be a file inside the plugin folder: {rel}"
                )));
            }
        }
    }
    if map.contains_key("team_settings")
        && facts.get("team_settings_valid").and_then(Value::as_bool) != Some(true)
    {
        return Err(error("team_settings must name a YAML file inside the plugin that maps team names to settings mappings"));
    }
    if let Some(problem) = step_error(map.get("work_steps"), &format!("plugin:{name}")) {
        return Err(error(format!(
            "{problem} (fix: list names like /standup under `work_steps:`)"
        )));
    }
    Ok(data.clone())
}

fn symlink_paths(root: &Path, current: &Path, out: &mut Vec<String>) -> Result<()> {
    for entry in std::fs::read_dir(current)? {
        let path = entry?.path();
        let metadata = std::fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            out.push(
                path.strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .into_owned(),
            );
        } else if metadata.is_dir() {
            symlink_paths(root, &path, out)?;
        }
    }
    Ok(())
}

/// Match a plugin ladder pattern without following a linked resource.
pub fn ladder_matches(root: &Path, pattern: &str) -> Option<Vec<PathBuf>> {
    let relative = Path::new(pattern);
    if relative.is_absolute() || has_parent(relative) || relative.file_name()? == "**" {
        return None;
    }
    let root_pattern = glob::Pattern::escape(root.to_str()?);
    let full_pattern = format!("{root_pattern}/{pattern}");
    let options = glob::MatchOptions {
        case_sensitive: true,
        require_literal_separator: true,
        require_literal_leading_dot: false,
    };
    let mut paths = glob::glob_with(&full_pattern, options)
        .ok()?
        .collect::<std::result::Result<Vec<_>, _>>()
        .ok()?;
    for path in &paths {
        path.strip_prefix(root).ok()?;
        for part in path.ancestors().take_while(|part| *part != root) {
            if std::fs::symlink_metadata(part)
                .ok()?
                .file_type()
                .is_symlink()
            {
                return None;
            }
        }
    }
    paths.sort();
    Some(paths)
}

/// `plugins.read_team_settings`: the team file as `(name, settings)` pairs.
/// None: the path or the content is not a team file.
pub fn read_team_settings(root: &Path, rel: &str) -> Option<Vec<(Canon, Canon)>> {
    let path = Path::new(rel);
    let file = root.join(path);
    if rel.is_empty()
        || path.is_absolute()
        || has_parent(path)
        || !inside(&file, root)
        || !file.is_file()
    {
        return None;
    }
    parse_teams(&std::fs::read_to_string(file).ok()?).ok()
}

/// A line number means the file needs repair. No number means the reader
/// cannot tell whether Python would accept it.
fn parse_teams(text: &str) -> std::result::Result<Vec<(Canon, Canon)>, Option<usize>> {
    use careerbrew_vault::{damaged, json_yaml, pyyaml_read};
    let teams = match pyyaml_read::read(text) {
        Ok(Canon::Map(teams)) => teams,
        Ok(_) => return Err(Some(1)),
        Err(pyyaml_read::NoValue::Refused(_)) => return Err(None),
        Err(pyyaml_read::NoValue::Error) => {
            let line = json_yaml::yaml_error_line(text).unwrap_or(1);
            return Err(Some(line.clamp(1, text.lines().count().max(1))));
        }
    };
    for (team, defaults) in &teams {
        let Canon::Str(key) = team else {
            return Err(Some(1));
        };
        let named = |field: &Canon| matches!(field, Canon::Str(s) if !s.trim().is_empty());
        if !named(team)
            || !matches!(defaults, Canon::Map(pairs) if pairs.iter().all(|(k,_)| named(k)))
        {
            return Err(Some(damaged::line_of(text, "yaml", &[key]).unwrap_or(1)));
        }
    }
    Ok(teams)
}

/// Probe only the facts the pure manifest decision consumes.
pub fn manifest_facts(data: &Value, root: &Path) -> Result<Value> {
    let mut links = Vec::new();
    symlink_paths(root, root, &mut links)?;
    links.sort();
    Ok(resource_facts(data, root, &links))
}

// Installation checks every link. During an inventory the separate walk
// accounts for skipped links, even when a directory cannot be listed.
fn resource_facts(data: &Value, root: &Path, links: &[String]) -> Value {
    let mut facts = json!({"symlinks": links, "provides": {}, "live": {}, "terms_inside": true});
    if let Some(team_settings) = data.get("team_settings") {
        facts["team_settings_valid"] = json!(
            links.is_empty()
                && team_settings
                    .as_str()
                    .is_some_and(|rel| read_team_settings(root, rel).is_some())
        );
    }
    if let Some(provides) = value::get(data, "provides").and_then(Value::as_object) {
        for paths in provides.values() {
            for item in value::strings(Some(paths)) {
                let path = Path::new(&item);
                let target = root.join(&item);
                let valid = !path.is_absolute() && !has_parent(path) && inside(&target, root);
                let exists = if valid {
                    glob::glob(&target.to_string_lossy())
                        .ok()
                        .is_some_and(|mut matches| matches.next().is_some())
                } else {
                    false
                };
                value::set(
                    value::get_mut(&mut facts, "provides").unwrap(),
                    &item,
                    json!({"inside": valid, "exists": exists}),
                );
            }
        }
    }
    if let Some(live) = value::get(data, "live").and_then(Value::as_object) {
        for rel in live.values() {
            let rel = value::text(Some(rel));
            let target = root.join(&rel);
            value::set(
                value::get_mut(&mut facts, "live").unwrap(),
                &rel,
                json!({"inside": inside(&target, root), "is_file": target.is_file()}),
            );
        }
    }
    if let Some(terms) = value::get(data, "sensitive_terms").and_then(Value::as_str) {
        let path = Path::new(terms);
        if !terms.is_empty() && !path.is_absolute() && !has_parent(path) {
            value::set(
                &mut facts,
                "terms_inside",
                Value::Bool(inside(&root.join(path), root)),
            );
        }
    }
    facts
}

pub(crate) fn step_name(raw: &str) -> Result<String> {
    let name = raw.trim();
    let body = name.strip_prefix('/').unwrap_or(name);
    if body.is_empty()
        || body.len() > 64
        || !body
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        || !body
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
        || body.contains("..")
    {
        return Err(error("use a command or skill name such as /standup"));
    }
    Ok(format!("/{body}"))
}

fn step_strings(value: Option<&Value>, field: &str) -> Result<Vec<String>> {
    // Python refuses a field that is written with no value.
    let items: Vec<Value> = match value {
        None => Vec::new(),
        Some(Value::String(item)) => vec![Value::String(item.clone())],
        Some(Value::Array(items)) => items.clone(),
        _ => {
            return Err(error(format!(
                "`{field}` must be a string or a list of strings"
            )))
        }
    };
    if items.len() > 10 {
        return Err(error(format!("`{field}` holds at most 10 entries")));
    }
    let mut out = Vec::new();
    for item in items {
        let item = item
            .as_str()
            .ok_or_else(|| error(format!("`{field}` must contain strings")))?;
        if item.is_empty() || item.chars().count() > 200 || item.chars().any(char::is_whitespace) {
            return Err(error(format!(
                "`{field}` entries need 1 to 200 characters with no spaces"
            )));
        }
        if !out.iter().any(|known| known == item) {
            out.push(item.to_owned());
        }
    }
    Ok(out)
}

/// Python's `shlex.split`: a backslash is literal inside single quotes, and
/// inside double quotes it escapes only `"` and itself. None for a command
/// with no closing quote or a last backslash, where Python raises.
fn shell_words(command: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut characters = command.chars();
    while let Some(character) = characters.next() {
        match character {
            '\\' => word.push(characters.next()?),
            '\'' => loop {
                match characters.next()? {
                    '\'' => break,
                    other => word.push(other),
                }
            },
            '"' => loop {
                match characters.next()? {
                    '"' => break,
                    '\\' => {
                        let next = characters.next()?;
                        if !matches!(next, '"' | '\\') {
                            word.push('\\');
                        }
                        word.push(next);
                    }
                    other => word.push(other),
                }
            },
            ' ' | '\t' | '\r' | '\n' => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
                continue;
            }
            other => word.push(other),
        }
        started = true;
    }
    if started {
        words.push(word);
    }
    Some(words)
}

fn command_line(value: Option<&Value>, field: &str) -> Result<()> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(());
    };
    let command = value
        .as_str()
        .ok_or_else(|| error(format!("`{field}` must be a command")))?;
    if command.trim().is_empty() {
        let example = if field == "verify" {
            "careerbrew feed check"
        } else {
            "careerbrew work feed cycle"
        };
        return Err(error(format!(
            "`{field}` must be a command, such as `{example}`"
        )));
    }
    if command.chars().count() > 500 || command.chars().any(|c| matches!(c, '\n' | '\r' | '\0')) {
        return Err(error(format!(
            "`{field}` must be one line of at most 500 characters"
        )));
    }
    let words =
        shell_words(command).ok_or_else(|| error(format!("`{field}` has an unclosed quote")))?;
    if field != "verify" {
        return Ok(());
    }
    let mut head = words;
    // `env` and the shells count by file name, so a full path is no way around.
    let name = |word: &String| word.rsplit('/').next().unwrap_or("").to_owned();
    if head.first().map(name).is_some_and(|word| word == "env") {
        head = head
            .into_iter()
            .skip(1)
            .filter(|argument| !argument.starts_with('-') && !argument.contains('='))
            .collect();
    }
    if head
        .first()
        .map(name)
        .is_some_and(|word| matches!(word.as_str(), "sh" | "bash" | "zsh"))
    {
        if let Some(index) = head.iter().position(|word| word == "-c") {
            head = head
                .get(index + 1)
                .map(|command| command.split_whitespace().next().unwrap_or("").into())
                .into_iter()
                .collect();
        }
    }
    // The whole word, as Python: `.venv/bin/python` names its interpreter.
    let first = head.first().map_or("", String::as_str);
    let bare = matches!(first, "python" | "python3")
        || first.strip_prefix("python3.").is_some_and(|version| {
            !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit())
        });
    if bare {
        return Err(error(format!(
            "`{field}` names its interpreter; never bare {first}"
        )));
    }
    Ok(())
}

const ALIASES: [(&str, &str); 2] = [
    ("longRunning", "long_running"),
    ("operatorTurn", "operator_turn"),
];

fn list_field(value: Option<&Value>, field: &str, where_: &str) -> Result<()> {
    for item in step_strings(value, field)? {
        if field == "after" {
            step_name(&item)?;
            continue;
        }
        let kinds: &[&str] = match field {
            "uses" => &["browser", "slack-draft", "file", "checkout"],
            "watch" => &["repo", "feed", "file"],
            _ => continue,
        };
        if !kinds
            .iter()
            .any(|kind| item.starts_with(&format!("{kind}:")) && item.len() > kind.len() + 1)
        {
            return Err(error(format!("{where_}: invalid `{field}` entry")));
        }
    }
    Ok(())
}

/// A work step can spell a field both ways. Python takes the one written later,
/// and only the YAML value still has that order.
fn later_aliases(mut manifest: Canon) -> Canon {
    let at = |pairs: &[(Canon, Canon)], name: &str| {
        pairs
            .iter()
            .position(|(key, _)| matches!(key, Canon::Str(key) if key == name))
    };
    if let Canon::Map(top) = &mut manifest {
        let steps = top
            .iter_mut()
            .find(|(key, _)| matches!(key, Canon::Str(key) if key == "work_steps"));
        if let Some((_, Canon::List(steps))) = steps {
            for step in steps {
                let Canon::Map(pairs) = step else { continue };
                for (old, new) in ALIASES {
                    if let (Some(a), Some(b)) = (at(pairs, old), at(pairs, new)) {
                        pairs.remove(a.min(b));
                    }
                }
            }
        }
    }
    manifest
}

fn read_manifest(ctx: &Context, root: &Path, create_key: bool) -> Result<Value> {
    let manifest =
        ctx.store()
            .read_yaml(&root.join(MANIFEST), Canon::Map(Vec::new()), create_key)?;
    Ok(value::from_canon(&later_aliases(manifest)))
}

/// Check team files before startup reads plugin policy or creates any files.
/// Use only validated relative paths and schema names in the diagnostic.
pub fn team_file_problem(ctx: &Context, selected: Option<&str>) -> Option<String> {
    use careerbrew_vault::damaged;
    let lock = read_lock(ctx, false).ok()?;
    let plugins = ctx.root.join("plugins");
    for name in lock_entries(&lock).ok()?.keys() {
        let root = plugins.join(name);
        if !valid_name(name) || !inside(&root, &plugins) {
            continue;
        }
        let manifest = read_manifest(ctx, &root, false).ok()?;
        let Some(rel) = manifest.get("team_settings").and_then(Value::as_str) else {
            continue;
        };
        let path = root.join(rel);
        if rel.is_empty()
            || rel.chars().any(char::is_control)
            || Path::new(rel).is_absolute()
            || has_parent(Path::new(rel))
            || !inside(&path, &root)
        {
            continue;
        }
        let text = path
            .is_file()
            .then(|| std::fs::read_to_string(&path).ok())
            .flatten();
        let (line, wrong) = match text.as_deref().map(parse_teams) {
            Some(Ok(teams)) => {
                let Some(team) = selected else { continue };
                let Some((_, settings)) = teams
                    .iter()
                    .find(|(k, _)| matches!(k, Canon::Str(name) if name==team))
                else {
                    continue;
                };
                let Some(key) = crate::team_settings::invalid_key(settings) else {
                    continue;
                };
                let line = damaged::line_of(text.as_deref()?, "yaml", &[team, key]).unwrap_or(1);
                (line, format!("invalid team setting {key}"))
            }
            Some(Err(None)) => continue,
            Some(Err(Some(line))) => (line, "invalid team_settings mapping".to_owned()),
            None => {
                return Some(damaged::file_message(
                    &format!("plugins/{name}/{rel}"),
                    "cannot read team_settings",
                    "restore the team file from a backup",
                ))
            }
        };
        return Some(damaged::message(
            &format!("plugins/{name}/{rel}"),
            &format!("line {line}"),
            &wrong,
            "restore the team file from a backup",
        ));
    }
    None
}

/// An installed manifest that the validator refuses.
pub struct RefusedManifest {
    /// The list field at fault, when one is. Never its value.
    pub field: Option<&'static str>,
}

/// The first refused manifest, read without a key, folder or mode change.
pub fn refused_manifest(ctx: &Context) -> Option<RefusedManifest> {
    let lock = read_lock(ctx, false).ok()?;
    for name in lock_entries(&lock).ok()?.keys() {
        let root = ctx.root.join("plugins").join(name);
        let manifest = read_manifest(ctx, &root, false).ok()?;
        let field = std::cell::Cell::new(None);
        let steps = |raw: Option<&Value>, origin: &str| {
            let mut at = None;
            let problem = check_work_steps(raw, origin, &mut at)
                .err()
                .map(|error| error.message);
            field.set(at);
            problem
        };
        let facts = manifest_facts(&manifest, &root);
        let checked = facts.and_then(|facts| {
            let version = careerbrew_vault::events::project_version();
            validate_manifest_data(&manifest, &facts, version, &steps)
        });
        if checked.is_err() {
            return Some(RefusedManifest { field: field.get() });
        }
    }
    None
}

/// `field` is set when a list field is the fault.
fn check_work_steps(
    raw: Option<&Value>,
    origin: &str,
    field: &mut Option<&'static str>,
) -> Result<()> {
    let Some(raw) = raw.filter(|value| !value.is_null()) else {
        return Ok(());
    };
    if raw.as_str() == Some("") {
        return Ok(());
    }
    let entries = raw.as_array().ok_or_else(|| {
        error(format!(
            "work_steps from {origin} must be a list of step names"
        ))
    })?;
    if entries.len() > 30 {
        return Err(error(format!("work_steps from {origin}: at most 30 steps")));
    }
    for entry in entries {
        let (raw_name, fields) = match entry {
            Value::String(name) => (name.clone(), Map::new()),
            Value::Object(fields) => {
                let Some(name) = fields.get("step").and_then(Value::as_str) else {
                    return Err(error(format!(
                        "a work step from {origin} needs a text `step:`"
                    )));
                };
                (name.to_owned(), fields.clone())
            }
            _ => {
                return Err(error(format!(
                    "a work step from {origin} must be a name or a mapping with `step:`"
                )))
            }
        };
        let step = step_name(&raw_name)?;
        let where_ = format!("work step {step} from {origin}");
        let mut normalized = Map::new();
        for (key, value) in fields {
            if key.as_str() == "step" {
                continue;
            }
            let key = ALIASES
                .iter()
                .find_map(|(old, new)| (key.as_str() == *old).then_some(*new))
                .unwrap_or(key.as_str());
            normalized.insert(key.to_owned(), value);
        }
        const FIELDS: &[&str] = &[
            "scope",
            "after",
            "long_running",
            "uses",
            "verify",
            "timeout",
            "cycle",
            "review_ask_cycle",
            "watch",
            "about",
            "operator_turn",
            "teams",
            "oncall",
        ];
        if let Some(unknown) = normalized
            .keys()
            .find(|key| !FIELDS.contains(&key.as_str()))
        {
            return Err(error(format!("{where_}: unknown field(s) {unknown}")));
        }
        let long = normalized
            .get("long_running")
            .unwrap_or(&Value::Bool(false));
        if !long.is_boolean() {
            return Err(error(format!("{where_}: `longRunning` is true or false")));
        }
        let operator = normalized
            .get("operator_turn")
            .unwrap_or(&Value::Bool(false));
        if !operator.is_boolean() || (operator == &Value::Bool(true) && long == &Value::Bool(true))
        {
            return Err(error(format!(
                "{where_}: operatorTurn cannot be longRunning"
            )));
        }
        // Python's order: the first fault is the one named.
        let mut list = |name: &'static str| {
            list_field(normalized.get(name), name, &where_).inspect_err(|_| *field = Some(name))
        };
        list("uses")?;
        command_line(normalized.get("verify"), "verify")?;
        if let Some(about) = normalized.get("about") {
            let about = about
                .as_str()
                .ok_or_else(|| error(format!("{where_}: `about` must be text")))?;
            if about.trim().is_empty()
                || about.chars().any(|c| matches!(c, '\n' | '\r' | '\0'))
                || about.split_whitespace().count() > 15
            {
                return Err(error(format!(
                    "{where_}: `about` is one plain line of at most 15 words"
                )));
            }
        }
        if let Some(timeout) = normalized.get("timeout").filter(|value| !value.is_null()) {
            if long == &Value::Bool(true)
                || timeout.is_boolean()
                || !timeout
                    .as_u64()
                    .is_some_and(|minutes| (1..=1440).contains(&minutes))
            {
                return Err(error(format!("{where_}: `timeout` is whole minutes from 1 to 1440 and never applies to a long-running step")));
            }
        }
        list("scope")?;
        list("after")?;
        for name in ["cycle", "review_ask_cycle"] {
            command_line(normalized.get(name), name)?;
        }
        list("watch")?;
        let teams = step_strings(normalized.get("teams"), "teams")?;
        if normalized.contains_key("teams") && teams.is_empty() {
            return Err(error(format!("{where_}: `teams` names at least one team")));
        }
        if normalized
            .get("oncall")
            .is_some_and(|value| !value.is_boolean())
        {
            return Err(error(format!("{where_}: `oncall` is true or false")));
        }
    }
    Ok(())
}

/// Real provider for the pure manifest decision; no work-step field is ignored.
pub fn work_step_error(raw: Option<&Value>, origin: &str) -> Option<String> {
    check_work_steps(raw, origin, &mut None)
        .err()
        .map(|error| error.message)
}

pub fn validate_manifest(data: &Value, root: &Path) -> Result<Value> {
    let facts = manifest_facts(data, root)?;
    // The version is built in, so validation works from any folder.
    let version = careerbrew_vault::events::project_version();
    validate_manifest_data(data, &facts, version, &work_step_error)
}

pub fn refresh_order(lock: &Value) -> Vec<String> {
    let plugins = value::get(lock, "plugins")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    fn visit(
        name: &str,
        plugins: &serde_json::Map<String, Value>,
        order: &mut Vec<String>,
        seen: &mut Vec<String>,
    ) {
        if order.iter().any(|item| item == name)
            || seen.iter().any(|item| item == name)
            || !plugins.contains_key(name)
        {
            return;
        }
        seen.push(name.to_owned());
        let base = value::get(&plugins[name], "extends")
            .and_then(Value::as_str)
            .unwrap_or("");
        visit(base, plugins, order, seen);
        order.push(name.to_owned());
    }
    let mut order = Vec::new();
    for name in plugins.keys() {
        visit(name, &plugins, &mut order, &mut Vec::new());
    }
    order
}

/// Strictest policy merge over supplied manifests and expanded target paths.
pub fn merge_policy(manifests: &[Value], expansions: &BTreeMap<String, String>) -> Value {
    let mut policy = json!({
        "allowed_routes": null,
        "allowed_connectors": null,
        "allowed_hosts": null,
        "secret_backends": null,
        "require_encrypted_backup": false,
        "backup_targets": null,
        "export_to_personal": null,
        "agent_may_read_business": false,
        "public_metrics": true,
    });
    // The telemetry_sink merge (issue #282): strictest wins, two different
    // non-off sinks never merge (a conflict refuses every send and says so).
    let mut chosen_sink: Option<(String, Value)> = None;
    let mut sink_conflict: Option<BTreeSet<String>> = None;
    let mut off_plugin: Option<String> = None;
    let mut telemetry_forbidden = None;
    let mut sink_plugins: BTreeSet<String> = BTreeSet::new();
    let mut votes = Vec::new();
    for manifest in manifests {
        let empty = json!({});
        let pol = value::get(manifest, "policy")
            .and_then(Value::as_object)
            .unwrap_or_else(|| empty.as_object().unwrap());
        let name = value::get(manifest, "name")
            .and_then(Value::as_str)
            .unwrap_or("");
        if pol.get("telemetry") == Some(&Value::Bool(false)) {
            telemetry_forbidden = Some(name.to_owned());
        }
        if let Some(sink) = pol.get("telemetry_sink").and_then(Value::as_object) {
            let kind = sink.get("kind").and_then(Value::as_str).unwrap_or("");
            if kind == "off" {
                off_plugin = Some(name.to_owned());
            } else {
                let mut canonical = Map::new();
                for field in [
                    "kind",
                    "url",
                    "token",
                    "index",
                    "sourcetype",
                    "consent",
                    "error_logs",
                    "path",
                ] {
                    if let Some(v) = sink.get(field) {
                        canonical.insert(field.to_owned(), v.clone());
                    }
                }
                canonical.entry("consent").or_insert(json!("ask"));
                canonical.entry("error_logs").or_insert(json!(false));
                sink_plugins.insert(name.to_owned());
                match &chosen_sink {
                    None => chosen_sink = Some((name.to_owned(), Value::Object(canonical))),
                    Some((_, current)) if *current == Value::Object(canonical) => {}
                    Some((earlier, _)) => {
                        sink_conflict = Some(BTreeSet::from([earlier.clone(), name.to_owned()]));
                    }
                }
            }
        }
        for key in &LIST_POLICY[..4] {
            if let Some(value) = pol.get(*key) {
                let mine = value::strings(Some(value))
                    .into_iter()
                    .collect::<BTreeSet<_>>();
                let current = value::get(&policy, key)
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect::<BTreeSet<_>>()
                    });
                let merged = current.map_or(mine.clone(), |current| {
                    current.intersection(&mine).cloned().collect()
                });
                value::set(
                    &mut policy,
                    key,
                    Value::Array(merged.into_iter().map(Value::String).collect()),
                );
            }
        }
        if let Some(level) = pol.get("export_to_personal").and_then(Value::as_str) {
            let level = if EXPORT_LEVELS.contains(&level) {
                level
            } else {
                "none"
            };
            let current = value::get(&policy, "export_to_personal")
                .and_then(Value::as_str)
                .unwrap_or("");
            let index = |name: &str| {
                EXPORT_LEVELS
                    .iter()
                    .position(|item| *item == name)
                    .unwrap_or(usize::MAX)
            };
            let selected = if current.is_empty() {
                level
            } else {
                EXPORT_LEVELS[index(current).min(index(level))]
            };
            value::set(&mut policy, "export_to_personal", json!(selected));
        }
        if pol.get("public_metrics") == Some(&Value::Bool(false)) {
            value::set(&mut policy, "public_metrics", Value::Bool(false));
        }
        if let Some(vote) = pol.get("agent_may_read_business") {
            votes.push(value::bool_value(Some(vote)));
        }
        if value::bool_value(pol.get("require_encrypted_backup")) {
            value::set(&mut policy, "require_encrypted_backup", Value::Bool(true));
        }
        if let Some(targets) = pol.get("backup_targets") {
            let mine = value::strings(Some(targets))
                .into_iter()
                .map(|target| expansions.get(&target).cloned().unwrap_or(target))
                .collect::<BTreeSet<_>>();
            let current = value::get(&policy, "backup_targets")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect::<BTreeSet<_>>()
                });
            let merged = current.map_or(mine.clone(), |current| {
                current.intersection(&mine).cloned().collect()
            });
            value::set(
                &mut policy,
                "backup_targets",
                Value::Array(merged.into_iter().map(Value::String).collect()),
            );
        }
    }
    if let Some(plugin) = off_plugin.or(telemetry_forbidden.filter(|_| chosen_sink.is_some())) {
        value::set(
            &mut policy,
            "telemetry_sink",
            json!({"kind": "off", "plugin": plugin}),
        );
    } else if let Some(plugins) = sink_conflict {
        let plugins = plugins.into_iter().collect::<Vec<_>>();
        let why = format!(
            "plugins {} set different telemetry sinks; refuse both",
            plugins.join(" and ")
        );
        value::set(
            &mut policy,
            "telemetry_sink",
            json!({"kind": "conflict", "plugins": plugins, "why": why}),
        );
    } else if let Some((plugin, mut sink)) = chosen_sink {
        let Value::Object(block) = &mut sink else {
            unreachable!()
        };
        block.insert("plugin".into(), json!(plugin));
        if sink_plugins.len() > 1 {
            block.insert(
                "plugins".into(),
                Value::Array(sink_plugins.into_iter().map(Value::String).collect()),
            );
        }
        value::set(&mut policy, "telemetry_sink", sink);
    }
    value::set(
        &mut policy,
        "agent_may_read_business",
        Value::Bool(!votes.is_empty() && votes.iter().all(|vote| *vote)),
    );
    policy
}

/// The planner checks this path before it uses the built-in defaults.
pub fn lock_path(root: &Path) -> PathBuf {
    root.join("plugins.lock.json")
}

fn read_lock(ctx: &Context, create_key: bool) -> Result<Value> {
    let store = ctx.store();
    let value = store.read_json(
        &lock_path(&ctx.root),
        careerbrew_vault::canon::Canon::Map(vec![(
            careerbrew_vault::canon::Canon::Str("plugins".into()),
            careerbrew_vault::canon::Canon::Map(Vec::new()),
        )]),
        create_key,
    )?;
    Ok(value::from_canon(&value))
}

/// Check every entry before any caller uses plugin metadata.
pub fn lock_entries(lock: &Value) -> Result<&Map<String, Value>> {
    let entries = lock
        .get("plugins")
        .and_then(Value::as_object)
        .ok_or_else(|| error("plugins.lock.json must contain a plugins object"))?;
    if entries.values().any(|entry| !entry.is_object()) {
        return Err(error("plugins.lock.json entries must be objects"));
    }
    Ok(entries)
}

pub fn lock(ctx: &Context) -> Result<Value> {
    let value = read_lock(ctx, true)?;
    lock_entries(&value)?;
    Ok(value)
}

/// Check installation metadata without creating a key or plugin directory.
pub fn incomplete_installation(ctx: &Context) -> Result<bool> {
    let lock = read_lock(ctx, false)?;
    let root = ctx.root.join("plugins");
    Ok(lock_entries(&lock)?
        .keys()
        .any(|name| !root.join(name).join(MANIFEST).is_file()))
}

fn save_lock(ctx: &Context, value: &Value) -> Result<()> {
    ctx.store()
        .write_json(&lock_path(&ctx.root), &value::to_canon(value))?;
    Ok(())
}

pub fn plugins_dir(ctx: &Context) -> Result<PathBuf> {
    std::fs::create_dir_all(&ctx.root)?;
    std::fs::set_permissions(&ctx.root, std::fs::Permissions::from_mode(0o700))?;
    let folder = ctx.root.join("plugins");
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

fn all_files(root: &Path, current: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(current)? {
        let path = entry?.path();
        let metadata = std::fs::symlink_metadata(&path)?;
        if metadata.is_dir() && !metadata.file_type().is_symlink() {
            all_files(root, &path, out)?;
        } else if metadata.is_file()
            && !path
                .strip_prefix(root)
                .unwrap_or(&path)
                .components()
                .any(|part| part.as_os_str() == ".git")
        {
            out.push(path);
        }
    }
    Ok(())
}

pub fn tree_hash(root: &Path) -> Result<String> {
    let mut files = Vec::new();
    all_files(root, root, &mut files)?;
    files.sort();
    let mut hash = Sha256::new();
    for path in files {
        hash.update(
            path.strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .as_bytes(),
        );
        hash.update([0]);
        hash.update(std::fs::read(path)?);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn copy_tree(source: &Path, dest: &Path, include_git: bool) -> Result<()> {
    std::fs::create_dir_all(dest)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        if !include_git && entry.file_name() == ".git" {
            continue;
        }
        let target = dest.join(entry.file_name());
        let metadata = std::fs::symlink_metadata(entry.path())?;
        if metadata.file_type().is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(entry.path())?, &target)?;
        } else if metadata.is_dir() {
            copy_tree(&entry.path(), &target, include_git)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
            std::fs::set_permissions(&target, metadata.permissions())?;
        }
    }
    Ok(())
}

pub fn command_files(manifest: &Value, root: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let provides = value::get(manifest, "provides").and_then(Value::as_object);
    for item in provides
        .and_then(|items| items.get("commands"))
        .map(|value| value::strings(Some(value)))
        .unwrap_or_default()
    {
        let pattern = root.join(item);
        let mut matches = glob::glob(&pattern.to_string_lossy())
            .map_err(|_| error("invalid command glob"))?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|_| error("command glob failed"))?;
        matches.sort();
        for path in matches {
            if path.is_dir() {
                let mut files = std::fs::read_dir(path)?
                    .collect::<std::result::Result<Vec<_>, _>>()?
                    .into_iter()
                    .map(|entry| entry.path())
                    .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
                    .collect::<Vec<_>>();
                files.sort();
                out.extend(files);
            } else if path.extension().is_some_and(|ext| ext == "md") {
                out.push(path);
            }
        }
    }
    Ok(out)
}

fn commands_dir() -> PathBuf {
    std::env::var_os("CAREERBREW_COMMANDS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".claude/commands"))
}

fn check_commands(name: &str, manifest: &Value, root: &Path, lock: &Value) -> Result<()> {
    let mut owned = BTreeMap::new();
    if let Some(plugins) = value::get(lock, "plugins").and_then(Value::as_object) {
        for (other, entry) in plugins {
            for file in value::strings(value::get(entry, "commands")) {
                owned.insert(file, other.clone());
            }
        }
    }
    for file in command_files(manifest, root)? {
        let filename = file.file_name().unwrap().to_string_lossy().into_owned();
        let owner = owned.get(&filename);
        if owner.is_some_and(|owner| owner != name)
            || (commands_dir().join(&filename).exists() && owner != Some(&name.to_owned()))
        {
            return Err(error(format!(
                "command /{} already exists and plugin {name} does not own it",
                file.file_stem().unwrap().to_string_lossy()
            )));
        }
    }
    Ok(())
}

/// Python's refusal before a write: an owned legacy command differs from its
/// installed source. The caller holds the plugin lock.
pub fn check_legacy_commands(name: &str) -> Result<()> {
    legacy_commands(name, &read_lock(&context()?, true)?, false)
}

/// Python's `_migrate_legacy_commands`: archive each owned legacy command,
/// then remove it. The caller holds the plugin lock.
pub fn migrate_legacy_commands(name: &str) -> Result<()> {
    legacy_commands(name, &read_lock(&context()?, true)?, true)
}

fn migrate_legacy(name: &str, lock: &Value) -> Result<()> {
    legacy_commands(name, lock, true)
}

fn legacy_commands(name: &str, lock: &Value, archive_them: bool) -> Result<()> {
    let ctx = context()?;
    let Some(entry) = value::get(lock, "plugins")
        .and_then(Value::as_object)
        .and_then(|items| items.get(name))
    else {
        return Ok(());
    };
    let owned = value::strings(value::get(entry, "commands"));
    let old_root = plugins_dir(&ctx)?.join(name);
    let manifest_path = old_root.join(MANIFEST);
    let manifest = if manifest_path.is_file() {
        value::from_canon(&ctx.store().read_yaml(
            &manifest_path,
            careerbrew_vault::canon::Canon::Map(Vec::new()),
            true,
        )?)
    } else {
        json!({})
    };
    let originals = command_files(&manifest, &old_root)?
        .into_iter()
        .map(|path| {
            (
                path.file_name().unwrap().to_string_lossy().into_owned(),
                path,
            )
        })
        .collect::<BTreeMap<_, _>>();
    for filename in &owned {
        let leaf = commands_dir().join(filename);
        if !leaf.exists() && !leaf.is_symlink() {
            continue;
        }
        let original = originals.get(filename);
        if leaf.is_symlink()
            || original.is_none_or(|path| {
                !path.is_file() || std::fs::read(path).ok() != std::fs::read(&leaf).ok()
            })
        {
            return Err(error("legacy command edited or prior source unavailable; preserve it and adopt changes into its source before refresh"));
        }
    }
    if !archive_them {
        return Ok(());
    }
    for filename in owned {
        let leaf = commands_dir().join(&filename);
        let Some(original) = originals.get(&filename) else {
            continue;
        };
        if !leaf.is_file() {
            continue;
        }
        let content = std::fs::read(&leaf)?;
        let digest = format!("{:x}", Sha256::digest(&content));
        let archive = ctx
            .root
            .join("command-archive")
            .join(name)
            .join(digest)
            .join(&filename);
        let text =
            String::from_utf8(content.clone()).map_err(|_| error("legacy command is not UTF-8"))?;
        if archive.exists() {
            if ctx.store().read_text(&archive, None, true)? != Some(text.clone()) {
                return Err(error(
                    "legacy command archive verification failed; existing archive preserved",
                ));
            }
        } else {
            ctx.store().write_text(&archive, &text)?;
        }
        if ctx.store().read_text(&archive, None, true)? != Some(text.clone()) {
            return Err(error(
                "legacy command archive verification failed; original preserved",
            ));
        }
        let mut receipt_path = archive.clone();
        receipt_path.set_extension("receipt.json");
        let receipt = json!({
            "sha256": format!("{:x}", Sha256::digest(&content)),
            "archive": archive.to_string_lossy(),
            "restore_target": leaf.to_string_lossy(),
            "source": original.to_string_lossy(),
        });
        ctx.store()
            .write_json(&receipt_path, &value::to_canon(&receipt))?;
        let readback = value::from_canon(&ctx.store().read_json(
            &receipt_path,
            careerbrew_vault::canon::Canon::Map(Vec::new()),
            true,
        )?);
        if readback != receipt {
            return Err(error(
                "legacy command archive receipt verification failed; original preserved",
            ));
        }
        std::fs::remove_file(leaf)?;
    }
    Ok(())
}

/// Write only the private source fragment. The synthetic adapter deliberately
/// does not invoke an external deployer; production activation is out of scope.
pub fn sync_command_sources(lock: &Value) -> Result<()> {
    sync_command_sources_as(lock, value::yaml_write)
}

/// Write the private fragment using the caller's YAML format.
pub fn sync_command_sources_as(
    lock: &Value,
    render: impl FnOnce(&Value) -> std::result::Result<String, String>,
) -> Result<()> {
    sync_command_sources_with(lock, render, |_| Ok(()))
}

fn sync_command_sources_with(
    lock: &Value,
    render: impl FnOnce(&Value) -> std::result::Result<String, String>,
    before_replace: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Result<()> {
    let ctx = context()?;
    let mut files = Vec::new();
    for (name, entry) in lock_entries(lock)? {
        let root = plugins_dir(&ctx)?.join(name);
        let manifest = value::from_canon(&ctx.store().read_yaml(
            &root.join(MANIFEST),
            careerbrew_vault::canon::Canon::Map(Vec::new()),
            true,
        )?);
        let selected = command_files(&manifest, &root)?;
        files.extend(
            selected
                .iter()
                .map(|path| resolved(path).to_string_lossy().into_owned()),
        );
        if !value::strings(value::get(entry, "commands")).is_empty() && selected.is_empty() {
            return Err(error(
                "plugin command source missing; run careerbrew plugin refresh",
            ));
        }
    }
    files.sort();
    files.dedup();
    let folder = ctx.root.join("agentbrew");
    let fragment = folder.join("Agentfile.yaml");
    if files.is_empty() && !fragment.exists() {
        return Ok(());
    }
    let text = render(&json!({"commands": files})).map_err(SetupError::plugin)?;
    write_metadata(&folder, &text, |file, _| file.metadata(), before_replace)
}

fn write_metadata(
    folder: &Path,
    text: &str,
    identify: impl FnOnce(&std::fs::File, &Path) -> std::io::Result<std::fs::Metadata>,
    before_replace: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Result<()> {
    let fragment = folder.join("Agentfile.yaml");
    std::fs::create_dir_all(folder)?;
    if folder.is_symlink() || !folder.is_dir() {
        return Err(error(
            "unsafe agent metadata directory; inspect the plugin data folder",
        ));
    }
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    // Automatic cleanup unlinks by name even if someone replaced the
    // entry. Hold the descriptor until the last ownership check.
    let (mut file, path) = tempfile::Builder::new()
        .prefix(".Agentfile.")
        .suffix(".tmp")
        .tempfile_in(folder)?
        .keep()
        .map_err(|_| SetupError::io())?;
    let owner = identify(&file, &path)?;
    let owned = || {
        std::fs::symlink_metadata(&path).is_ok_and(|current| {
            current.is_file() && (current.dev(), current.ino()) == (owner.dev(), owner.ino())
        })
    };
    let result = (|| -> Result<()> {
        file.write_all(text.as_bytes())?;
        file.flush()?;
        before_replace(&path)?;
        if !owned() {
            return Err(error("agent metadata temporary ownership changed"));
        }
        std::fs::rename(&path, fragment)?;
        Ok(())
    })();
    if result.is_err() && owned() {
        let _ = std::fs::remove_file(&path);
    }
    result
}

/// Resource IDs used by the plugin installer to detect overlapping ladders.
pub fn resource_ids(manifest: &Value, root: &Path) -> Result<BTreeSet<String>> {
    let mut ids = BTreeSet::new();
    let Some(paths) = value::get(manifest, "provides")
        .and_then(Value::as_object)
        .and_then(|items| items.get("ladders"))
    else {
        return Ok(ids);
    };
    for item in value::strings(Some(paths)) {
        for path in glob::glob(&root.join(item).to_string_lossy())
            .map_err(|_| error("invalid ladder glob"))?
            .flatten()
        {
            if path.is_file() {
                let ladder = value::from_canon(&context()?.store().read_yaml(
                    &path,
                    careerbrew_vault::canon::Canon::Map(Vec::new()),
                    false,
                )?);
                let id = value::get(&ladder, "id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| path.file_stem().map(|v| v.to_string_lossy().into_owned()))
                    .unwrap_or_default();
                ids.insert(format!("ladder:{id}"));
            }
        }
    }
    Ok(ids)
}

fn check_conflicts(name: &str, manifest: &Value, root: &Path, lock: &Value) -> Result<()> {
    let mine = resource_ids(manifest, root)?;
    let ctx = context()?;
    for (other, _) in value::get(lock, "plugins")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        if other == name {
            continue;
        }
        let other_root = plugins_dir(&ctx)?.join(other);
        let manifest = value::from_canon(&ctx.store().read_yaml(
            &other_root.join(MANIFEST),
            careerbrew_vault::canon::Canon::Map(Vec::new()),
            true,
        )?);
        if !mine
            .intersection(&resource_ids(&manifest, &other_root)?)
            .next()
            .is_none()
        {
            return Err(error(format!("plugin {name} conflicts with {other}")));
        }
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Installed {
    pub name: String,
    pub entry: Value,
    pub manifest: Value,
    pub root: PathBuf,
}

thread_local! {
    // All readers in one synchronous diagnostic command (including policy,
    // redaction and coverage) must see the same installed plugin rules.
    static INVENTORY_READ: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Scope to one CLI invocation on this thread. Restore the prior mode even on unwind.
/// Installation always uses strict validate_manifest, independent of this scope.
pub fn with_inventory_read<T>(run: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            INVENTORY_READ.set(self.0);
        }
    }
    let _restore = Restore(INVENTORY_READ.replace(true));
    run()
}

pub fn installed() -> Result<Vec<Installed>> {
    installed_with_check(true)
}

pub fn installed_with_check(check: bool) -> Result<Vec<Installed>> {
    installed_in(&context()?, check)
}

/// The plugins of one data root.
pub fn installed_in(ctx: &Context, check: bool) -> Result<Vec<Installed>> {
    let lock = read_lock(ctx, true)?;
    let mut out = Vec::new();
    for (name, entry) in lock_entries(&lock)? {
        let root = ctx.root.join("plugins").join(name);
        let inventory = INVENTORY_READ.get();
        if inventory && (!valid_name(name) || root.is_symlink() || root.join(MANIFEST).is_symlink())
        {
            return Err(error("cannot inspect a linked plugin root or manifest"));
        }
        let manifest = read_manifest(ctx, &root, true)?;
        if check {
            let checked = if inventory {
                // An extra link must appear in the inventory. Keep validation
                // of the manifest and the bounds on its declared resources.
                let facts = resource_facts(&manifest, &root, &[]);
                validate_manifest_data(
                    &manifest,
                    &facts,
                    careerbrew_vault::events::project_version(),
                    &work_step_error,
                )
            } else {
                validate_manifest(&manifest, &root)
            };
            checked.map_err(|e| {
                error(format!(
                    "installed plugin {name} has an invalid manifest: {} (fix: `careerbrew plugin add <its folder>` again, or `careerbrew plugin remove {name}`)",
                    e.message
                ))
            })?;
        }
        out.push(Installed {
            name: name.clone(),
            entry: entry.clone(),
            manifest,
            root,
        });
    }
    Ok(out)
}

/// Whether one Python statement imports the package or a module in it.
fn imports_careerbrew(statement: &str) -> bool {
    let ours = |module: &str| module == "careerbrew" || module.starts_with("careerbrew.");
    let statement = statement.trim_start();
    if let Some(names) = statement.strip_prefix("import ") {
        return names
            .split(',')
            .any(|name| name.split_whitespace().next().is_some_and(ours));
    }
    statement
        .strip_prefix("from ")
        .and_then(|rest| rest.split_once(" import "))
        .is_some_and(|(module, _)| ours(module.trim()))
}

/// A hash inside a quoted command or string does not end the source line.
fn before_comment(line: &str) -> &str {
    let mut quote = None;
    let mut chars = line.char_indices();
    while let Some((at, ch)) = chars.next() {
        match ch {
            '\\' => {
                chars.next();
            }
            '#' if quote.is_none() => return &line[..at],
            '"' | '\'' if quote.is_none() => quote = Some(ch),
            _ if quote == Some(ch) => quote = None,
            _ => {}
        }
    }
    line
}

/// Match literal module arguments, including assignments. Ignore quoted examples.
fn dynamic_import(statement: &str) -> bool {
    let mut quote = None;
    let mut chars = statement.char_indices();
    while let Some((at, ch)) = chars.next() {
        if ch == '\\' {
            chars.next();
        } else if quote == Some(ch) {
            quote = None;
        } else if quote.is_none() && matches!(ch, '"' | '\'') {
            quote = Some(ch);
        } else if quote.is_none()
            && matches!(ch, 'i' | 'r')
            && !statement[..at].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.'))
        {
            let call = &statement[at..];
            let Some(arg) = call
                .strip_prefix("importlib.import_module")
                .or_else(|| call.strip_prefix("runpy.run_module"))
                .and_then(|rest| rest.trim_start().strip_prefix('('))
                .map(str::trim_start)
            else {
                continue;
            };
            if let Some(module) = arg
                .strip_prefix(['\'', '"'])
                .and_then(|s| s.strip_prefix("careerbrew"))
            {
                if module.starts_with(['.', '\'', '"']) {
                    return true;
                }
            }
        }
    }
    false
}

fn imports_package(line: &str) -> bool {
    let uses_package = |statement: &str| {
        imports_careerbrew(statement)
            || statement.split_once(':').is_some_and(|(head, body)| {
                matches!(
                    head.split_whitespace().next(),
                    Some(
                        "if" | "elif"
                            | "else"
                            | "for"
                            | "while"
                            | "with"
                            | "try"
                            | "except"
                            | "finally"
                            | "def"
                            | "class"
                            | "case"
                            | "async"
                    )
                ) && imports_careerbrew(body)
            })
            || dynamic_import(statement)
    };
    before_comment(line).split(';').any(uses_package)
}

pub enum PythonCommand<'a> {
    Words(&'a [&'a str]),
    Text(&'a str),
}

/// Classify the executable and its arguments without executing any command.
/// Keep argv boundaries. Only shell text and nested command strings need splitting.
pub fn uses_python(command: PythonCommand<'_>) -> bool {
    fn detect(input: PythonCommand<'_>, depth: usize) -> bool {
        if depth > 16 {
            return false;
        }
        let mut words = match input {
            PythonCommand::Words(words) => words,
            PythonCommand::Text(text) => {
                let text = text.trim_start();
                let text = before_comment(text.strip_prefix("#!").unwrap_or(text));
                let Some(tokens) = shell_words(text) else {
                    return false;
                };
                let args: Vec<_> = tokens.iter().map(String::as_str).collect();
                return args
                    .split(|s| matches!(*s, "&&" | "||" | ";" | "|"))
                    .any(|part| detect(PythonCommand::Words(part), depth + 1));
            }
        };
        let mut runner = false;
        while let Some((&program, args)) = words.split_first() {
            let path = Path::new(program);
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            if (runner && program == "careerbrew")
                || path.ends_with(".venv/bin/careerbrew")
                || path.ends_with("venv/bin/careerbrew")
            {
                return true;
            }
            if name.starts_with("python") {
                return args.windows(2).any(|pair| match pair[0] {
                    "-m" => {
                        pair[1] == "careerbrew"
                            || pair[1]
                                .strip_prefix("careerbrew.")
                                .is_some_and(|s| !s.is_empty())
                    }
                    "-c" => pair[1].lines().any(imports_package),
                    _ => false,
                });
            }
            if matches!(name, "sh" | "bash" | "zsh" | "fish" | "dash" | "ksh") {
                return args.windows(2).any(|pair| {
                    matches!(pair[0], "-c" | "-lc")
                        && detect(PythonCommand::Text(pair[1]), depth + 1)
                });
            }
            words = match name {
                "env" | "exec" | "command" => args,
                "uv" | "pipx" if args.first() == Some(&"run") => {
                    runner = true;
                    &args[1..]
                }
                "uvx" => {
                    runner = true;
                    args
                }
                _ => return false,
            };
            while let Some((&word, rest)) = words.split_first() {
                if word == "--" {
                    words = rest;
                    break;
                }
                if name == "env" && word.contains('=') {
                    words = rest;
                    continue;
                }
                if !word.starts_with('-') {
                    break;
                }
                words = if matches!(
                    word,
                    "--project"
                        | "--directory"
                        | "--with"
                        | "--with-editable"
                        | "--with-requirements"
                        | "--python"
                        | "-p"
                        | "--from"
                        | "--spec"
                        | "--extra"
                        | "--group"
                        | "--index"
                        | "--index-url"
                        | "--env-file"
                        | "--config-file"
                        | "--cache-dir"
                        | "--unset"
                        | "-u"
                        | "-C"
                ) {
                    rest.get(1..).unwrap_or_default()
                } else {
                    rest
                };
            }
        }
        false
    }
    detect(command, 0)
}

fn python_form_line(line: &str) -> Option<&'static str> {
    if !line.contains("careerbrew")
        || !(imports_package(line) || uses_python(PythonCommand::Text(line)))
    {
        return None;
    }
    Some(replacement(line))
}

fn replacement(line: &str) -> &'static str {
    if line.contains("careerbrew.work.drafts") {
        "careerbrew draft"
    } else if line.contains("careerbrew.checkup_runs") {
        "careerbrew checkup-runs"
    } else if line.contains("careerbrew.day.watch") {
        "careerbrew day watch on"
    } else if line.contains("-m careerbrew ") {
        "careerbrew"
    } else {
        "the careerbrew command (docs/plugins.md)"
    }
}

fn command_document(path: &Path, text: &str) -> Option<Value> {
    match path.extension()?.to_str()? {
        "json" => serde_json::from_str(text).ok(),
        "yaml" | "yml" => value::yaml_read(text).ok(),
        "toml" => toml::from_str(text).ok(),
        _ => None,
    }
}

/// Only pair an executable with arguments in the same hook or server.
fn structured_python_form(node: &Value) -> Option<&'static str> {
    match node {
        Value::Object(map) => {
            for key in ["command", "run"] {
                let Some(command) = map.get(key) else {
                    continue;
                };
                match command {
                    Value::String(text) if !map.contains_key("args") => {
                        if uses_python(PythonCommand::Text(text)) {
                            return Some(replacement(text));
                        }
                    }
                    Value::String(_) | Value::Array(_) => {
                        let mut words: Vec<_> = match command {
                            Value::String(s) => vec![s.as_str()],
                            Value::Array(items) => items
                                .iter()
                                .map(|v| v.as_str().unwrap_or_default())
                                .collect(),
                            _ => unreachable!(),
                        };
                        if let Some(args) = map.get("args").and_then(Value::as_array) {
                            words.extend(args.iter().map(|v| v.as_str().unwrap_or_default()));
                        }
                        if uses_python(PythonCommand::Words(&words)) {
                            return Some(replacement(&format!("{} ", words.join(" "))));
                        }
                    }
                    _ => (),
                }
            }
            map.values().find_map(structured_python_form)
        }
        Value::Array(items) => items.iter().find_map(structured_python_form),
        _ => None,
    }
}

/// One scan of the installed trees. Paths always start at the plugin name.
#[derive(Default)]
pub struct PythonInventory {
    pub files: usize,
    pub by_lines: usize,
    pub binaries: usize,
    pub caches: usize,
    pub skipped: Vec<String>,
    pub uses: Vec<(String, &'static str)>,
}

impl PythonInventory {
    pub fn status(&self) -> &'static str {
        if !self.skipped.is_empty() {
            "not complete"
        } else if self.uses.is_empty() {
            "ready"
        } else {
            "uses found"
        }
    }

    pub fn examples(&self) -> &[String] {
        &self.skipped[..self.skipped.len().min(3)]
    }
}

/// Each installed plugin file that needs the Python package, as
/// `plugin/path`, with the replacement. Those files stop when Python leaves.
pub fn python_form(plugins: &[Installed]) -> PythonInventory {
    let mut scan = PythonInventory::default();
    for plugin in plugins {
        let relative = |path: &Path| {
            let inside = path
                .strip_prefix(&plugin.root)
                .expect("walk stays under plugin");
            Path::new(&plugin.name)
                .join(inside)
                .to_string_lossy()
                .into_owned()
        };
        let mut folders = vec![plugin.root.clone()];
        while let Some(folder) = folders.pop() {
            let Ok(entries) = std::fs::read_dir(&folder) else {
                scan.skipped.push(relative(&folder));
                continue;
            };
            for entry in entries {
                let Ok(entry) = entry else {
                    scan.skipped.push(relative(&folder));
                    continue;
                };
                let path = entry.path();
                let Ok(meta) = entry.metadata() else {
                    scan.skipped.push(relative(&path));
                    continue;
                };
                if meta.is_dir() {
                    match entry.file_name().to_str() {
                        Some(".git") => (),
                        Some("__pycache__") => scan.caches += 1,
                        Some("node_modules") => scan.skipped.push(relative(&path)),
                        _ => folders.push(path),
                    }
                    continue;
                }
                if meta.is_file()
                    && path
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| {
                            matches!(
                                ext.to_ascii_lowercase().as_str(),
                                "png"
                                    | "jpg"
                                    | "jpeg"
                                    | "gif"
                                    | "webp"
                                    | "ico"
                                    | "pdf"
                                    | "pyc"
                                    | "zip"
                                    | "gz"
                                    | "xz"
                                    | "bz2"
                                    | "tar"
                                    | "woff"
                                    | "woff2"
                                    | "ttf"
                                    | "mp3"
                                    | "mp4"
                                    | "wav"
                            )
                        })
                {
                    scan.binaries += 1;
                    continue;
                }
                if !meta.is_file() || meta.len() > 1 << 20 || meta.mode() & 0o444 == 0 {
                    scan.skipped.push(relative(&path));
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else {
                    scan.skipped.push(relative(&path));
                    continue;
                };
                scan.files += 1;
                let document = command_document(&path, &text);
                scan.by_lines += usize::from(document.is_none());
                let structured = document.as_ref().and_then(structured_python_form);
                if let Some(replacement) =
                    structured.or_else(|| text.lines().find_map(python_form_line))
                {
                    scan.uses.push((relative(&path), replacement));
                }
            }
        }
    }
    scan.uses.sort();
    scan.skipped.sort();
    scan
}

fn stamp() -> String {
    careerbrew_vault::clock::read().unwrap_or_else(|_| "1970-01-01T00:00:00+00:00".into())
}

pub fn add(source: &Path, allow_exec: bool) -> Result<Value> {
    add_source(&source.to_string_lossy(), allow_exec)
}

pub fn add_source(source: &str, allow_exec: bool) -> Result<Value> {
    add_source_at(source, allow_exec, None)
}

fn checked_defaults<'a>(
    ctx: &Context,
    manifest: &'a Value,
) -> Result<Option<&'a Map<String, Value>>> {
    let defaults = value::get(manifest, "settings_defaults")
        .filter(|_| value::get(manifest, "team_settings").is_none())
        .and_then(Value::as_object)
        .filter(|items| !items.is_empty());
    if defaults.is_some() {
        careerbrew_vault::settings::rewrite_preflight(&ctx.root, &ctx.store())
            .ok_or_else(|| SetupError::new("OSError", "could not read settings.yaml"))?
            .map_err(|message| SetupError::new("SettingsRewriteError", message))?;
    }
    Ok(defaults)
}

pub(crate) fn check_reinstall_settings(ctx: &Context, folder: &Path) -> Result<()> {
    let source = read_manifest(ctx, folder, false)?;
    checked_defaults(ctx, &source)?;
    Ok(())
}

fn add_source_at(source: &str, allow_exec: bool, installed_at: Option<&str>) -> Result<Value> {
    let ctx = context()?;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    let source_path = crate::expand_user(Path::new(source), &home);
    let local = source_path.is_dir();
    // Read the candidate before changing anything in the data folder.
    // Python makes `plugins/` first, so a refused source leaves that folder
    // here too. Only a settings refusal leaves the data folder as it was.
    let scratch = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let candidate = scratch.path().join("candidate");
    // Copy or clone the source, then read and check its manifest.
    let read_candidate = || -> Result<Value> {
        if local {
            copy_tree(&source_path, &candidate, false)?;
        } else {
            let done = Command::new("git")
                .args(["clone", "--depth", "1", source])
                .arg(&candidate)
                .stdin(std::process::Stdio::null())
                .output()?;
            if !done.status.success() {
                return Err(error(
                    "could not clone plugin source (fix: check the URL and your git access)",
                ));
            }
        }
        let manifest_path = candidate.join(MANIFEST);
        if !manifest_path.exists() {
            return Err(error("no careerbrew-plugin.yaml at the plugin root"));
        }
        let manifest = read_manifest(&ctx, &candidate, true)?;
        validate_manifest(&manifest, &candidate)?;
        Ok(manifest)
    };
    let manifest = match read_candidate() {
        Ok(manifest) => manifest,
        Err(problem) => {
            plugins_dir(&ctx)?;
            return Err(problem);
        }
    };
    let defaults = checked_defaults(&ctx, &manifest)?;
    let staging = plugins_dir(&ctx)?.join(".staging");
    let _ = std::fs::remove_dir_all(&staging);
    match std::fs::rename(&candidate, &staging) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::CrossesDevices => {
            copy_tree(&candidate, &staging, !local)?;
        }
        Err(error) => return Err(error.into()),
    }
    let name = value::text(value::get(&manifest, "name"));
    let mut lock = lock(&ctx)?;
    let base = value::get(&manifest, "extends")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !base.is_empty()
        && !value::get(&lock, "plugins")
            .and_then(Value::as_object)
            .is_some_and(|items| items.contains_key(base))
    {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(error(format!(
            "plugin {name} extends {base}, which is not installed"
        )));
    }
    if let Err(problem) = check_conflicts(&name, &manifest, &staging, &lock)
        .and_then(|()| check_commands(&name, &manifest, &staging, &lock))
    {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(problem);
    }
    migrate_legacy(&name, &lock)?;
    let dest = plugins_dir(&ctx)?.join(&name);
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::rename(&staging, &dest)?;
    std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o700))?;
    let commands = command_files(&manifest, &dest)?
        .iter()
        .map(|path| Value::String(path.file_name().unwrap().to_string_lossy().into_owned()))
        .collect::<Vec<_>>();
    if let Some(defaults) = defaults {
        let path = ctx.root.join("settings.yaml");
        let mut settings = value::from_canon(&ctx.store().read_yaml(
            &path,
            careerbrew_vault::canon::Canon::Map(Vec::new()),
            true,
        )?);
        for key in ["ladder", "target_level"] {
            if let Some(default) = defaults.get(key).filter(|v| v.is_string()) {
                let current = value::get(&settings, key).and_then(Value::as_str);
                let generic = match key {
                    "ladder" => "generic-swe",
                    _ => "senior",
                };
                let base_default = if base.is_empty() {
                    None
                } else {
                    let base_manifest = value::from_canon(&ctx.store().read_yaml(
                        &plugins_dir(&ctx)?.join(base).join(MANIFEST),
                        careerbrew_vault::canon::Canon::Map(Vec::new()),
                        true,
                    )?);
                    value::get(&base_manifest, "settings_defaults")
                        .and_then(|items| items.get(key))
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                };
                if current.is_none_or(|current| {
                    current == generic || base_default.as_deref() == Some(current)
                }) {
                    value::set(&mut settings, key, default.clone());
                }
            }
        }
        ctx.store().write_yaml(&path, &value::to_canon(&settings))?;
    }
    let now = installed_at.map(str::to_owned).unwrap_or_else(stamp);
    let prior = value::get(&lock, "plugins")
        .and_then(Value::as_object)
        .and_then(|items| items.get(&name))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let first = value::get(&prior, "first_installed_at")
        .or_else(|| value::get(&prior, "installed_at"))
        .and_then(Value::as_str)
        .unwrap_or(&now);
    let entry = json!({
        "name": name,
        "version": value::text(value::get(&manifest, "version")),
        "source": if local { "local-folder" } else { source },
        "local_path": if local {
            Value::String(resolved(&source_path).to_string_lossy().into_owned())
        } else {
            Value::Null
        },
        "tree_sha256": tree_hash(&dest)?,
        "installed_at": now,
        "first_installed_at": first,
        "exec_allowed": allow_exec,
        "extends": if base.is_empty() { Value::Null } else { json!(base) },
        "commands": commands,
        "origin": format!("plugin:{name}"),
    });
    value::set(
        value::get_mut(&mut lock, "plugins").unwrap(),
        &name,
        entry.clone(),
    );
    save_lock(&ctx, &lock)?;
    sync_command_sources(&lock)?;
    Ok(entry)
}

pub fn verify() -> Result<Vec<(String, bool)>> {
    installed()?
        .into_iter()
        .map(|plugin| {
            let expected = value::text(value::get(&plugin.entry, "tree_sha256"));
            Ok((plugin.name.clone(), tree_hash(&plugin.root)? == expected))
        })
        .collect()
}

pub fn refresh() -> Result<Vec<String>> {
    refresh_at(None)
}

/// Reinstall using the caller's ISO UTC timestamp when supplied.
pub fn refresh_at(installed_at: Option<&str>) -> Result<Vec<String>> {
    let lock = lock(&context()?)?;
    let order = refresh_order(&lock);
    for name in &order {
        let entry = &value::get(&lock, "plugins").unwrap()[name];
        if value::get(entry, "tag").is_some() {
            return Err(error("signed release requires careerbrew plugin refresh"));
        }
        let local = value::get(entry, "local_path")
            .and_then(Value::as_str)
            .filter(|path| !path.is_empty());
        let source = local
            .or_else(|| value::get(entry, "source").and_then(Value::as_str))
            .filter(|source| *source != "local-folder")
            .ok_or_else(|| error("plugin was installed before refresh existed"))?;
        if local.is_some() && !Path::new(source).is_dir() {
            return Err(error(format!(
                "plugin {name}: its source folder was moved or deleted; the installed copy is unchanged"
            )));
        }
        add_source_at(
            source,
            value::bool_value(value::get(entry, "exec_allowed")),
            installed_at,
        )?;
    }
    if order.is_empty() {
        sync_command_sources(&lock)?;
    }
    Ok(order)
}

fn purge_origin(ctx: &Context, origin: &str) -> Result<usize> {
    let day = ctx.root.join("day");
    std::fs::create_dir_all(&day)?;
    let lock = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(day.join("inbox.lock"))?;
    // SAFETY: the invocation owns this descriptor; Drop releases the lock.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(SetupError::io());
    }
    let inbox_path = day.join("inbox.json");
    let inbox = ctx.store().read_json(
        &inbox_path,
        careerbrew_vault::canon::Canon::Map(Vec::new()),
        true,
    )?;
    let inbox = value::from_canon(&inbox);
    let items = value::get(&inbox, "items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let kept = items
        .iter()
        .filter(|item| value::get(item, "origin").and_then(Value::as_str) != Some(origin))
        .cloned()
        .collect::<Vec<_>>();
    let inbox_purged = items.len() - kept.len();
    if inbox_purged > 0 {
        ctx.store()
            .write_json(&inbox_path, &value::to_canon(&json!({"items": kept})))?;
    }
    let mut files = Vec::new();
    all_files(&ctx.root, &ctx.root, &mut files)?;
    let mut purged = inbox_purged;
    for path in files {
        if path
            .extension()
            .is_none_or(|extension| extension != "jsonl")
            || path
                .strip_prefix(&ctx.root)
                .unwrap_or(&path)
                .components()
                .any(|part| part.as_os_str() == "logs")
        {
            continue;
        }
        let rows = ctx.store().read_jsonl(&path, true)?;
        let before = rows.len();
        let mut kept = Vec::new();
        for row in rows {
            let value = value::from_canon(&row);
            if value::get(&value, "origin").and_then(Value::as_str) == Some(origin) {
                purged += 1;
            } else {
                kept.push(row);
            }
        }
        if kept.len() != before {
            ctx.store().write_jsonl(&path, &kept)?;
        }
    }
    Ok(purged)
}

pub fn remove(name: &str, purge_data: bool) -> Result<Value> {
    let ctx = context()?;
    let mut lock = lock(&ctx)?;
    if !value::get(&lock, "plugins")
        .and_then(Value::as_object)
        .is_some_and(|items| items.contains_key(name))
    {
        return Err(error(format!("plugin {name} is not installed")));
    }
    let dependents = installed_with_check(false)?
        .into_iter()
        .filter(|plugin| {
            value::get(&plugin.manifest, "extends").and_then(Value::as_str) == Some(name)
        })
        .map(|plugin| plugin.name)
        .collect::<Vec<_>>();
    if !dependents.is_empty() {
        return Err(error(format!(
            "plugin {name} is extended by {dependents:?}; remove those first"
        )));
    }
    migrate_legacy(name, &lock)?;
    let _ = std::fs::remove_dir_all(plugins_dir(&ctx)?.join(name));
    value::get_mut(&mut lock, "plugins")
        .and_then(Value::as_object_mut)
        .unwrap()
        .remove(name);
    save_lock(&ctx, &lock)?;
    sync_command_sources(&lock)?;
    let purged = if purge_data {
        purge_origin(&ctx, &format!("plugin:{name}"))?
    } else {
        0
    };
    for folder in ["out", "cache"] {
        let _ = std::fs::remove_dir_all(ctx.root.join(folder));
    }
    let _ = std::fs::remove_file(ctx.root.join("jobs/strategy.json"));
    Ok(json!({"removed": 1, "purged_records": purged}))
}

pub fn effective_policy() -> Result<Value> {
    let plugins = installed()?;
    let manifests = plugins
        .iter()
        .map(|plugin| plugin.manifest.clone())
        .collect::<Vec<_>>();
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    let mut expansions = BTreeMap::new();
    for manifest in &manifests {
        if let Some(targets) =
            value::get(manifest, "policy").and_then(|policy| value::get(policy, "backup_targets"))
        {
            for target in value::strings(Some(targets)) {
                expansions.insert(
                    target.clone(),
                    crate::expand_user(Path::new(&target), &home)
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }
    Ok(merge_policy(&manifests, &expansions))
}

pub fn detect() -> Result<Vec<(String, Vec<String>)>> {
    let mut out = Vec::new();
    for plugin in installed()? {
        let mut fired = Vec::new();
        for var in value::strings(
            value::get(&plugin.manifest, "detect").and_then(|det| value::get(det, "env")),
        ) {
            if std::env::var_os(&var).is_some_and(|value| !value.is_empty()) {
                fired.push(format!("env:{var}"));
            }
        }
        out.push((plugin.name, fired));
    }
    Ok(out)
}

#[cfg(test)]
mod metadata_tests {
    use super::write_metadata;
    use std::{fs, io, os::unix::fs::symlink};

    #[test]
    fn failed_identity_leaves_an_unverified_path() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let file = folder.join("Agentfile.yaml");
        fs::write(&file, "previous").unwrap();
        let mut created = None;
        let result = write_metadata(
            folder,
            "commands: []\n",
            |fd, path| {
                fd.lock()?;
                created = Some(path.to_owned());
                Err(io::Error::other("identity failed"))
            },
            |_| panic!("unexpected replace"),
        );
        assert!(result.is_err());
        let path = created.unwrap();
        // A leaked descriptor would still hold the exclusive lock.
        fs::File::open(&path).unwrap().try_lock().unwrap();
        assert_eq!(fs::read_to_string(file).unwrap(), "previous");
        assert!(path.exists());
    }

    #[test]
    fn failed_replace_leaves_a_swapped_link_and_its_target() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let file = folder.join("Agentfile.yaml");
        let other = folder.join("foreign");
        fs::write(&file, "previous").unwrap();
        fs::write(&other, "foreign").unwrap();
        let mut swapped = None;
        let result = write_metadata(
            folder,
            "commands: []\n",
            |file, _| file.metadata(),
            |path| {
                fs::remove_file(path)?;
                symlink(&other, path)?;
                swapped = Some(path.to_owned());
                Err(io::Error::other("replace failed"))
            },
        );
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(file).unwrap(), "previous");
        assert_eq!(fs::read_to_string(other).unwrap(), "foreign");
        assert!(swapped.unwrap().is_symlink());
    }

    #[test]
    fn changed_identity_prevents_publication() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Agentfile.yaml");
        fs::write(&file, "previous").unwrap();
        let mut swapped = None;
        let error = write_metadata(
            dir.path(),
            "commands: []\n",
            |file, _| file.metadata(),
            |path| {
                fs::remove_file(path)?;
                fs::write(path, "foreign")?;
                swapped = Some(path.to_owned());
                Ok(())
            },
        )
        .unwrap_err();
        assert!(error.message.contains("ownership changed"));
        assert_eq!(fs::read_to_string(file).unwrap(), "previous");
        assert_eq!(fs::read_to_string(swapped.unwrap()).unwrap(), "foreign");
    }

    #[test]
    fn failed_replace_only_cleans_the_owned_entry() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let file = folder.join("Agentfile.yaml");
        let foreign = folder.join(".Agentfile.foreign.tmp");
        fs::write(&file, "previous").unwrap();
        fs::write(&foreign, "foreign").unwrap();
        let mut attempted = false;
        let result = write_metadata(
            folder,
            "commands: []\n",
            |file, _| file.metadata(),
            |_| {
                attempted = true;
                Err(io::Error::other("replace failed"))
            },
        );
        assert!(result.is_err() && attempted);
        assert_eq!(fs::read_to_string(file).unwrap(), "previous");
        assert_eq!(fs::read_to_string(foreign).unwrap(), "foreign");
        assert_eq!(fs::read_dir(folder).unwrap().count(), 2);
    }

    #[test]
    fn metadata_refuses_a_linked_parent() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let folder = dir.path().join("agentbrew");
        symlink(outside.path(), &folder).unwrap();
        let error = write_metadata(
            &folder,
            "commands: []\n",
            |file, _| file.metadata(),
            |_| Ok(()),
        )
        .unwrap_err();
        assert!(error.message.contains("metadata directory"));
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    }

    #[test]
    fn concurrent_metadata_is_complete_and_private() {
        use careerbrew_vault::{bulk, store::Store};
        use std::{os::unix::fs::PermissionsExt, sync::mpsc, thread, time::Duration};

        let names = ["SYNTHETIC_PRIVATE_ALPHA", "SYNTHETIC_PRIVATE_BETA"];
        if std::env::var_os("CB_METADATA_CHILD").is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .env_clear()
                .env("CB_METADATA_CHILD", "1")
                .args([
                    "--exact",
                    "plugins::metadata_tests::concurrent_metadata_is_complete_and_private",
                    "--nocapture",
                ])
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            for stream in [output.stdout, output.stderr] {
                let text = String::from_utf8_lossy(&stream);
                assert!(names.iter().all(|name| !text.contains(name)));
            }
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("agentbrew");
        let store = Store::new(root.path(), true, &|_| panic!("unexpected key read"));
        std::env::set_var("CAREERBREW_HOME", root.path());
        let commands = names.map(|name| {
            let plugin = root.path().join("plugins").join(name);
            fs::create_dir_all(&plugin).unwrap();
            fs::write(
                plugin.join(super::MANIFEST),
                "provides: {commands: [command.md]}\n",
            )
            .unwrap();
            let file = plugin.join("command.md");
            fs::write(&file, "synthetic command").unwrap();
            file.canonicalize().unwrap().to_str().unwrap().to_owned()
        });
        let read = |path: &std::path::Path| {
            crate::value::yaml_read(&fs::read_to_string(path).unwrap()).unwrap()
        };
        let wait = Duration::from_secs(10);
        thread::scope(|scope| {
            let mut paused = Vec::new();
            for name in names {
                let (send, ready) = mpsc::channel();
                let (resume, start) = mpsc::channel();
                scope.spawn(move || {
                    let lock = serde_json::json!({"plugins":{(name):{"commands":true}}});
                    super::sync_command_sources_with(&lock, super::value::yaml_write, |path| {
                        send.send(path.to_owned()).unwrap();
                        start.recv_timeout(wait).unwrap();
                        Ok(())
                    })
                    .unwrap();
                });
                paused.push((ready, resume));
            }
            let paths = paused
                .iter()
                .map(|(ready, _)| ready.recv_timeout(wait).unwrap())
                .collect::<Vec<_>>();
            assert_ne!(paths[0], paths[1]);
            let selected = bulk::files(&store).unwrap();
            for (path, command) in paths.iter().zip(&commands) {
                assert_eq!(path.extension().unwrap(), "tmp");
                assert_eq!(
                    fs::metadata(path).unwrap().permissions().mode() & 0o7777,
                    0o600
                );
                assert!(!selected.contains(path));
                assert_eq!(read(path), serde_json::json!({"commands":[command]}));
            }
            for (_, resume) in paused {
                resume.send(()).unwrap();
            }
        });
        let result = read(&folder.join("Agentfile.yaml"));
        assert!(commands
            .iter()
            .any(|command| result == serde_json::json!({"commands":[command]})));
        assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
    }
}
