//! `GET /api/setup` (#1280): the machine role, the installed plugins, their
//! merged policy and the state of each connector, through the libraries the
//! `machine`, `plugin` and `connectors` commands use.
//!
//! The native view can add a monthly warning category. It omits amounts.
//!
//! The server turns None into a setup error naming the records to inspect.

use crate::json::{self, J};
use crate::reads::Answer;
use careerbrew_setup::plugins;
use careerbrew_sources::connectors;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub fn setup(ctx: &Context) -> Option<Answer> {
    let (body, missing) = view(ctx)?;
    for kind in missing {
        crate::server::emit(
            &ctx.root,
            "secret.missing",
            vec![("source_kind", Canon::Str(kind))],
        );
    }
    Some(Ok(body))
}

/// The sentence for records the setup view cannot read.
pub const BAD_SETUP: &str = "The setup view cannot be built. Inspect work/sources.yaml, work/connectors.yaml, settings.yaml and the installed plugins with careerbrew data show. Check access or repair the file, then retry.";

/// The key order of Python's dicts: `server.setup`'s plugin rows,
/// `plugins.merge_policy` and `connectors.status`.
const PLUGIN_KEYS: &[&str] = &["name", "version", "extends", "exec", "provides"];
const POLICY_KEYS: &[&str] = &[
    "allowed_routes",
    "allowed_connectors",
    "allowed_hosts",
    "secret_backends",
    "require_encrypted_backup",
    "backup_targets",
    "export_to_personal",
    "agent_may_read_business",
    "public_metrics",
];
const STATUS_KEYS: &[&str] = &[
    "kind",
    "origin",
    "secret",
    "secret_ok",
    "missing",
    "ready",
    "steps",
];

fn to_j(value: &Value) -> Option<J> {
    crate::views::canon_to_j(&careerbrew_setup::value::to_canon(value))
}

/// The rows of `key` in one data or plugin file; a file that is not there or
/// is empty has none. `mine` is the owner's file: there Python iterates an
/// empty mapping as no rows. A plugin file's mapping stops Python.
fn rows(ctx: &Context, path: &Path, key: &str, mine: bool) -> Option<Vec<Value>> {
    // The store defaults only missing or empty YAML to Null.
    let doc = ctx.store().read_yaml(path, Canon::Null, false).ok()?;
    match careerbrew_setup::value::from_canon(&doc) {
        Value::Null => Some(Vec::new()),
        Value::Object(map) => match map.get(key) {
            None => Some(Vec::new()),
            Some(Value::Array(items)) if items.iter().all(Value::is_object) => Some(items.clone()),
            Some(Value::Object(empty)) if mine && empty.is_empty() => Some(Vec::new()),
            Some(_) => None,
        },
        _ => None,
    }
}

const DEFAULT_OUTLOOK: &str = "keychain:careerbrew.outlook.refresh";
pub(crate) const FEED_SIGN_IN: &str =
    "Renew the failed Outlook sign-in in your work feed settings.";

/// The terminal writer replaces every Outlook entry in connectors.yaml.
/// Separate sources keep their own references. Choose a safe instruction
/// for this response even if the failed source's position has changed.
#[derive(Default)]
struct Sources {
    rows: Vec<Value>,
    // Only this range belongs to work/connectors.yaml. The earlier
    // work/sources.yaml rows also have origin "user".
    managed: std::ops::Range<usize>,
    feed_settings: bool,
}

impl Sources {
    fn append(&mut self, items: Vec<Value>, origin: &str, managed: bool) {
        if managed {
            self.managed = self.rows.len()..self.rows.len() + items.len();
        }
        for mut row in items {
            if !managed && row["kind"] == "outlook" {
                self.feed_settings = true;
            }
            row["origin"] = json!(origin);
            self.rows.push(row);
        }
    }

    // The connect command replaces all entries of this kind in one file.
    // It cannot fix an independent source or select one of several accounts.
    fn separate_step(&self, index: usize, state: &Value) -> Option<String> {
        let source = &self.rows[index];
        let field = match connectors::setup_gap(source).map(|(_, name)| name) {
            Some("base_url") => "site address",
            Some("email") => "email address",
            Some("user") => "username",
            Some("token") => "token reference",
            _ => "connection settings",
        };
        if index < self.managed.start {
            return Some(format!(
                "Check the {field} for this entry in work/sources.yaml."
            ));
        }
        if index >= self.managed.end {
            if let Some(name) =
                state["missing"]
                    .as_array()?
                    .iter()
                    .find_map(|key| match key.as_str()? {
                        "email" => Some("email address"),
                        "user" => Some("username"),
                        _ => None,
                    })
            {
                return Some(format!("Keep your {name} in a private entry in work/connectors.yaml. Ask the maintainer to remove this per-person entry from the shared plugin, then refresh it."));
            }
            if state["secret_ok"] == false || connectors::setup_gap(source).is_none() {
                return Some(
                    "Check the local credential for this plugin connection and retry the pull."
                        .into(),
                );
            }
            return Some(format!("Ask the plugin maintainer to check the {field} for this entry, then refresh the plugin."));
        }
        self.rows[self.managed.clone()]
            .iter()
            .filter(|other| other["kind"] == source["kind"])
            .nth(1)
            .map(|_| format!("Check the {field} for this entry in work/connectors.yaml. Keep the other accounts."))
    }
}

/// `evidence.sources_list()`: the owner's sources, then each plugin's.
fn sources(ctx: &Context, repo: &Path) -> Option<Sources> {
    let mut out = Sources::default();
    for (file, key) in [
        ("work/sources.yaml", "sources"),
        ("work/connectors.yaml", "connectors"),
    ] {
        out.append(
            rows(ctx, &ctx.root.join(file), key, true)?,
            "user",
            key == "connectors",
        );
    }
    let files: Vec<(String, PathBuf)> =
        careerbrew_tutor::engine::resources(&ctx.root, repo, "evidence_sources").ok()?;
    for (origin, path) in files {
        for key in ["sources", "connectors"] {
            out.append(rows(ctx, &path, key, false)?, &origin, false);
        }
    }
    // Count the combined list, including connections split across files.
    out.feed_settings |= out
        .rows
        .iter()
        .filter(|row| row["kind"] == "outlook")
        .nth(1)
        .is_some();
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

// Only read existing records in this data root. A missing or unreadable
// optional record must not prevent a work session from opening.
fn work_record(ctx: &Context, name: &str) -> Option<Value> {
    let text = ctx.store().read_text_beneath(Path::new(name)).ok()?;
    serde_json::from_str(&text).ok()
}

pub(crate) fn outlook_status(ctx: &Context) -> Option<bool> {
    work_record(ctx, "work/outlook-auth.json")?["reconnect"].as_bool()
}

/// Compare names only for this response. Never resolve or return a credential.
struct GraphDevices {
    rows: Vec<(&'static str, String)>,
    complete: bool,
}

impl GraphDevices {
    fn read(ctx: &Context) -> Self {
        let mut devices = Self {
            rows: Vec::new(),
            complete: true,
        };
        for (file, key, kind) in [
            (careerbrew_day::meetings::FILE, "calendars", "calendar"),
            ("mail.yaml", "accounts", "mail"),
        ] {
            // An unreadable file prevents a claim that every reference
            // matches. Keep the known targets from the other file.
            if devices.append(ctx, file, key, kind).is_none() {
                devices.complete = false;
            }
        }
        devices
    }

    fn append(&mut self, ctx: &Context, file: &str, key: &str, kind: &'static str) -> Option<()> {
        use careerbrew_vault::atomic::StoreError;
        let text = match ctx.store().read_text_beneath(Path::new(file)) {
            Ok(text) => text,
            Err(StoreError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => return Some(()),
            Err(_) => return None,
        };
        let doc = careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
        let doc = careerbrew_setup::value::from_canon(&doc);
        if doc.is_null() || (doc.is_object() && doc.get(key).is_none()) {
            return Some(());
        }
        for row in doc[key].as_array()? {
            if !row.is_object() {
                self.complete = false;
            } else if row["kind"] == "graph" && row["auth"] == "device" {
                self.rows
                    .push((kind, row["token"].as_str().unwrap_or_default().to_owned()));
            }
        }
        Some(())
    }
}

/// Calendar, mail and feed refreshes share one boolean in this data root.
/// Only a single, matching sign-in can identify the failed or renewed feed.
fn single_outlook(ctx: &Context, configured: &[Value]) -> bool {
    let mut outlook = configured.iter().filter(|cfg| cfg["kind"] == "outlook");
    let Some(source) = outlook.next() else {
        return false;
    };
    if outlook.next().is_some() || source["origin"] != "user" || source["auth"] != "device" {
        return false;
    }
    let Some(reference) = source["token"].as_str().filter(|s| !s.is_empty()) else {
        return false;
    };
    let devices = GraphDevices::read(ctx);
    devices.complete && devices.rows.iter().all(|(_, token)| token == reference)
}

#[derive(Clone, Copy)]
enum OutlookStep {
    Default,
    Feed,
    Account(&'static str),
}

impl OutlookStep {
    fn field(self) -> (&'static str, J) {
        match self {
            Self::Default => ("outlook_reconnect", J::Bool(true)),
            Self::Feed => ("outlook_setup", json::s("feed")),
            Self::Account(kind) => ("outlook_setup", json::s(kind)),
        }
    }
}

fn outlook_reminder(
    ctx: &Context,
    configured: &Sources,
    unread: &[careerbrew_feed::unread::Unread],
    calendar_failed: bool,
) -> Option<OutlookStep> {
    let feed = configured
        .rows
        .iter()
        .any(|s| s["kind"] == "outlook" && s["auth"] == "device");
    let GraphDevices {
        rows: devices,
        complete,
    } = GraphDevices::read(ctx);
    // A flag left by a removed account says nothing about the device
    // that remains. Keep independent mailbox and calendar repairs visible.
    if unread
        .iter()
        .any(|row| removed_outlook(&configured.rows, row))
    {
        if !complete {
            return Some(OutlookStep::Account("connections"));
        }
        if calendar_failed && feed {
            return Some(if devices.iter().any(|(kind, _)| *kind == "calendar") {
                OutlookStep::Account("connections")
            } else {
                OutlookStep::Feed
            });
        }
        let (kind, _) = devices.first()?;
        return Some(OutlookStep::Account(
            if devices.iter().all(|(other, _)| other == kind) {
                *kind
            } else {
                "connections"
            },
        ));
    }
    if feed && configured.feed_settings {
        return Some(if devices.is_empty() {
            OutlookStep::Feed
        } else {
            OutlookStep::Account("connections")
        });
    }
    // The terminal command saves the default reference. A separate Graph
    // account keeps its original reference even after that command succeeds.
    if let Some((kind, _)) = devices.iter().find(|(_, token)| token != DEFAULT_OUTLOOK) {
        let target = if feed || devices.iter().any(|(other, _)| other != kind) {
            "connections"
        } else {
            *kind
        };
        return Some(OutlookStep::Account(target));
    }
    if !complete {
        return Some(OutlookStep::Account("connections"));
    }
    (feed || !devices.is_empty()).then_some(OutlookStep::Default)
}

pub(crate) fn today_setup(ctx: &Context, errors: &[String]) -> Option<(&'static str, J)> {
    // A later successful refresh can clear the flag in the same plan.
    let failed = errors
        .iter()
        .any(|e| e == careerbrew_day::meetings::RECONNECT);
    let reconnect = failed || outlook_status(ctx) == Some(true);
    let configured = sources(ctx, &careerbrew_vault::checkout::root()).unwrap_or_default();
    if reconnect {
        let step = outlook_reminder(ctx, &configured, &crate::views::unread_sources(ctx), failed);
        // The calendar error itself can already supply a sign-in instruction.
        if failed || step.is_some() {
            return step.map(OutlookStep::field);
        }
    }
    // Full Setup may request a credential. Today reads configuration only.
    let (kind, missing) = configured.rows.iter().find_map(connectors::setup_gap)?;
    Some((
        "connection_setup",
        json::obj(vec![
            ("tool", json::s(crate::labels::label(kind))),
            ("missing", json::s(missing)),
        ]),
    ))
}

/// Return tools whose saved connect command could replace a different
/// account. Inspect the current files as well as the failed pull's count.
pub(crate) fn reconcile_feed(
    ctx: &Context,
    unread: &mut [careerbrew_feed::unread::Unread],
) -> BTreeSet<String> {
    let mut separate: BTreeSet<_> = unread
        .iter()
        .filter(|row| row.connect_command().is_some())
        .map(|row| row.kind.clone())
        .collect();
    if separate.is_empty() && !unread.iter().any(outlook_failure) {
        return separate;
    }
    let Some(configured) = sources(ctx, &careerbrew_vault::checkout::root()) else {
        return separate;
    };
    reconcile_outlook(ctx, outlook_status(ctx), &configured.rows, unread);
    separate.retain(|kind| {
        if kind == "outlook" {
            return configured.feed_settings;
        }
        let mut entries = configured
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row["kind"] == kind.as_str());
        !entries
            .next()
            .is_some_and(|(i, _)| configured.managed.contains(&i))
            || entries.next().is_some()
            || unread
                .iter()
                .any(|row| row.kind == *kind && (row.of != 1 || row.origin != "user"))
    });
    separate
}

// A plugin can save a Keychain repair instead of a connect command.
// Both describe the source group as it was at the last pull.
fn outlook_failure(row: &careerbrew_feed::unread::Unread) -> bool {
    row.kind == "outlook" && row.repair().is_some()
}

// Positions in a smaller group cannot identify a surviving account.
fn removed_outlook(configured: &[Value], row: &careerbrew_feed::unread::Unread) -> bool {
    outlook_failure(row)
        && configured
            .iter()
            .filter(|source| source["kind"] == "outlook" && source["origin"] == row.origin)
            .count()
            < row.of
}

fn reconcile_outlook(
    ctx: &Context,
    status: Option<bool>,
    configured: &[Value],
    unread: &mut [careerbrew_feed::unread::Unread],
) {
    let refreshed = status == Some(false)
        && unread
            .iter()
            .any(careerbrew_feed::unread::Unread::outlook_sign_in)
        && single_outlook(ctx, configured);
    for row in unread {
        if removed_outlook(configured, row) || (refreshed && row.of == 1 && row.outlook_sign_in()) {
            row.request_fresh_pull();
        }
    }
}

/// Same local month, expiry and projection as day budget. Only a fixed
/// category reaches the browser and its response cache.
pub(crate) fn budget_warning(ctx: &Context) -> Option<&'static str> {
    warning_with_lifetime(ctx).map(|(category, _)| category)
}

fn warning_with_lifetime(ctx: &Context) -> Option<(&'static str, Duration)> {
    use careerbrew_workday::budget::{self, Outlook};
    let data = work_record(ctx, budget::FILE)?;
    let now =
        crate::focus_views::clock(ctx)?.with_timezone(&careerbrew_tutor::local_zone(&ctx.root));
    let outlook = budget::saved_outlook(&data, now)?;
    let Outlook::Known { point, .. } = &outlook else {
        return None;
    };
    let category = if point.spent >= point.limit {
        "reached"
    } else if outlook.over() {
        "projected"
    } else if 0.9 * point.limit - point.spent <= f64::EPSILON * point.limit {
        // A decimal amount at exactly 90% can be one rounding step below the product.
        "near"
    } else {
        return None;
    };
    Some((category, point.remaining(&now)))
}

/// One server instance keeps only the category between visible-page polls.
/// A new data version or the end of the reading's lifetime forces a fresh read.
#[derive(Default)]
pub(crate) struct BudgetPoll {
    version: String,
    cached: Option<(SystemTime, Duration, Option<&'static str>)>,
}

impl BudgetPoll {
    pub(crate) fn read(&mut self, ctx: &Context, version: &str) -> Option<&'static str> {
        let start = match careerbrew_vault::clock::text() {
            None => SystemTime::now(),
            Some(pin) => {
                // A wall time without an offset needs the settings zone.
                let Some(at) = careerbrew_vault::clock::aware_at(&pin) else {
                    return budget_warning(ctx);
                };
                SystemTime::from(at)
            }
        };
        if let Some((at, ttl, category)) = self.cached {
            if self.version == version && start.duration_since(at).is_ok_and(|age| age < ttl) {
                return category;
            }
        }
        let retry = Duration::from_secs(60);
        let (category, ttl) = warning_with_lifetime(ctx)
            .map_or((None, retry), |(category, left)| {
                (Some(category), left.min(retry))
            });
        version.clone_into(&mut self.version);
        self.cached = Some((start, ttl, category));
        category
    }
}

/// The answer, and the kind of each secret that did not resolve.
fn view(ctx: &Context) -> Option<(J, Vec<String>)> {
    let repo = careerbrew_vault::checkout::root();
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
    let outlook = outlook_status(ctx);
    let reconnect = outlook == Some(true);
    let unresolved = std::cell::RefCell::new(Vec::new());
    let missing = |kind: &str| unresolved.borrow_mut().push(kind.to_owned());
    let secrets = connectors::MachineSecrets {
        allowed,
        missing: &missing,
    };
    let mut unread = crate::views::unread_sources(ctx);
    let configured = sources(ctx, &repo)?;
    let reminder = reconnect
        .then(|| outlook_reminder(ctx, &configured, &unread, false))
        .flatten();
    reconcile_outlook(ctx, outlook, &configured.rows, &mut unread);
    let slot = |source: &Value| format!("{}/{}", source["origin"], source["kind"]);
    let mut counts = BTreeMap::<String, usize>::new();
    for source in &configured.rows {
        *counts.entry(slot(source)).or_default() += 1;
    }
    let mut places = BTreeMap::<String, usize>::new();
    let feed_step = matches!(reminder, Some(OutlookStep::Default | OutlookStep::Feed));
    // A shared flag cannot mark an unrelated connector unready. Its own
    // saved pull or missing credential can still identify the failed row.
    let specific = feed_step && single_outlook(ctx, &configured.rows);
    let mut instructed = false;
    let mut first_device = None;
    let mut states = Vec::new();
    for (index, source) in configured.rows.iter().enumerate() {
        if source["kind"].as_str().is_some_and(connectors::is_kind) {
            let mut state = connectors::status_with(source, &secrets, specific).ok()?;
            // The last pull could not read it, or not all of it (#3332).
            // After a change of the set, a place can name another one.
            let place = places.entry(slot(source)).or_default();
            *place += 1;
            let of = counts.get(&slot(source)).copied();
            let row = unread.iter().find(|row| {
                source["kind"] == row.kind
                    && source["origin"] == row.origin
                    && row.place == *place
                    && Some(row.of) == of
            });
            let separate =
                if state["ready"] == false || row.and_then(|r| r.connect_command()).is_some() {
                    configured.separate_step(index, &state)
                } else {
                    None
                };
            if source["kind"] == "outlook"
                && source["auth"] == "device"
                && (specific || state["secret_ok"] == false)
            {
                if instructed {
                    state["steps"][0] = json!("Use the Outlook sign-in step above.");
                } else if configured.feed_settings {
                    state["steps"][0] = json!(FEED_SIGN_IN);
                }
                instructed = true;
            } else if state["ready"] == false {
                if let Some(instruction) = &separate {
                    state["steps"] = json!([instruction]);
                }
            }
            if let Some((row, mut step)) = row.and_then(|row| Some((row, row.setup_step()?))) {
                // Keep the explanation and date even when the command already appears.
                if row.kind == "outlook" && row.repair() == Some("careerbrew connect outlook") {
                    if instructed || configured.feed_settings {
                        step = step
                            .trim_end_matches(" Run: careerbrew connect outlook")
                            .to_owned();
                        if !instructed {
                            step.push(' ');
                            step.push_str(FEED_SIGN_IN);
                        }
                    }
                    instructed = true;
                } else if let (Some(instruction), Some(fix)) = (&separate, row.connect_command()) {
                    step = step
                        .trim_end_matches(&format!(" Run: {fix}"))
                        .replace(&format!(" Run `{fix}`."), "");
                    if state["ready"] == true {
                        step.push(' ');
                        step.push_str(instruction);
                    }
                }
                // A part that is missing is no setup fault.
                if row.repair().is_some() {
                    state["ready"] = json!(false);
                }
                state["steps"].as_array_mut()?.push(json!(step));
            }
            if first_device.is_none() && source["kind"] == "outlook" && source["auth"] == "device" {
                first_device = Some(states.len());
            }
            states.push(state);
        }
    }
    // Older panels render only connector steps. Give them the shared
    // instruction once without marking a particular connection as broken.
    if feed_step && !instructed {
        if let Some(index) = first_device {
            let step = if configured.feed_settings {
                FEED_SIGN_IN
            } else {
                "One Outlook connection needs sign-in. Run `careerbrew connect outlook` in your terminal."
            };
            states[index]["steps"].as_array_mut()?.push(json!(step));
            instructed = true;
        }
    }
    let states = states
        .iter()
        .map(|state| Some(json::keys_first(to_j(state)?, STATUS_KEYS)))
        .collect::<Option<Vec<_>>>()?;
    let mut fields = vec![
        (
            "role",
            json::s(careerbrew_setup::machine::role().ok()?.as_str()),
        ),
        (
            "plugins",
            J::List(
                installed
                    .iter()
                    .map(|plugin| Some(json::keys_first(to_j(&plugin_row(plugin)?)?, PLUGIN_KEYS)))
                    .collect::<Option<Vec<_>>>()?,
            ),
        ),
        ("policy", json::keys_first(to_j(&policy)?, POLICY_KEYS)),
        ("connectors", J::List(states)),
    ];
    // A feed repair cannot renew a separate mailbox or calendar.
    if let Some(step) = reminder.filter(|_| !instructed || !feed_step) {
        fields.push(step.field());
    }
    if let Some(warning) = budget_warning(ctx) {
        fields.push(("budget_warning", json::s(warning)));
    }
    Some((json::obj(fields), unresolved.take()))
}

#[cfg(test)]
mod tests {
    use super::POLICY_KEYS;
    use std::collections::BTreeSet;

    /// A key `merge_policy` adds must get its place in Python's order here.
    #[test]
    fn every_policy_key_has_its_place() {
        let policy = careerbrew_setup::plugins::merge_policy(&[], &Default::default());
        let keys: BTreeSet<&str> = policy
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, POLICY_KEYS.iter().copied().collect());
    }
}
