//! Native CLI handlers owned by `rust-06` (see `steps/mod.rs`).
//!
//! Each line is redacted as Python's `say` does it (`Ctx::say_terms`, read
//! before any write).
//!
//! `sync export <file>` writes the encrypted personal → corporate settings
//! bundle, as Python's `sync.export` does. Only the success path is served:
//! every case where Python prints `error:` (a corporate machine, a bundle
//! inside the data folder, no pairing key) refuses before any write, and
//! Python then prints its own error.
//!
//! `sync import <file>` reads such a bundle on a corporate machine and
//! writes the accepted ladder and target level into `settings.yaml`, as
//! Python's `sync.import_bundle` does. It is served only when every value
//! `settings.yaml` holds, before and after, is a plain YAML word (see
//! `plain_word`), so the text equals PyYAML's `safe_dump`; the ladders are
//! the repo's own (no plugin ladders, no `ladders/` folder in the data root). Every
//! error case, and any input Python could read otherwise, refuses before
//! the write.
//!
use super::{say_text, Ctx};
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust06.rs`.
pub const COMMANDS: &[&str] = &["sync.export", "sync.import"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-06",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if args.flag("scores") {
        return Some(scores(name, args.text("file"), ctx));
    }
    match name {
        "sync.export" => export(args.text("file")?, ctx),
        "sync.import" => import(args.text("file")?, ctx),
        _ => None,
    }
}

fn scores(name: &str, file: Option<&str>, ctx: &Ctx) -> Outcome {
    use careerbrew_vault::lesson_scores as scores;
    let Some(terms) = ctx.say_terms() else {
        return super::rust14::cli_error(
            ctx,
            name,
            "syncerror",
            "Check output settings and retry.",
        );
    };
    let result = (|| -> scores::Result<&str> {
        let vault = careerbrew_vault::transfer::Context::from_env()
            .map_err(|_| "Check the data folder and retry.")?;
        if vault.root != ctx.root {
            return Err("Check the data folder and retry.");
        }
        let home = std::env::var("HOME").map_err(|_| scores::PAIR)?;
        let pair = pair_key_path(&home).ok_or(scores::PAIR)?;
        careerbrew_vault::keyfile::require_outside_data_root(&pair, &ctx.root)
            .map_err(|_| "Keep the pairing key outside the data folder.")?;
        let key = read_pairing_key(&pair).ok_or(scores::PAIR)?;
        let path = careerbrew_vault::keyfile::expand_user(
            file.ok_or("Give a score file name.")?,
            &vault.home,
        )
        .map_err(|_| "Choose a file outside the data folder.")?;
        let path = std::env::current_dir()
            .map_err(|_| "Choose a readable working folder.")?
            .join(path);
        let today = careerbrew_teacher::today(&ctx.root).to_string();
        if name == "sync.export" {
            let public = super::rust21::repo()
                .and_then(|r| super::rust21::public_cards(&r))
                .ok_or("Check the public card folder and retry.")?;
            let rows = careerbrew_teacher::study::local_scores(&ctx.root, &public)
                .map_err(|_| "Check the local lesson and card records and retry.")?;
            scores::export(&vault, &path, &key, &today, rows)?;
            Ok("Exported lesson scores.")
        } else {
            scores::import(
                &vault,
                &path,
                &key,
                &today,
                &careerbrew_teacher::stamp(&ctx.root),
            )?;
            Ok("Imported lesson scores.")
        }
    })();
    match result {
        Ok(message) => Outcome {
            stdout: say_text(message, &terms),
            stderr: String::new(),
            code: 0,
            emit_event: true,
        },
        Err(message) => super::rust14::cli_error(
            ctx,
            name,
            "syncerror",
            &careerbrew_policy::outputs::redact(message, &terms),
        ),
    }
}
/// `sync.SETTINGS_KEYS`, in Python's order.
const SETTINGS_KEYS: &[&str] = &["ladder", "target_level"];

/// A set, non-empty `HOME`, and no `~user` key path: the vault context then
/// resolves the same key files Python does.
fn env_is_plain() -> bool {
    if std::env::var("HOME").map_or(true, |home| home.is_empty()) {
        return false;
    }
    for key in ["CAREERBREW_KEY_FILE", "CAREERBREW_PAIR_KEY_FILE"] {
        if let Ok(value) = std::env::var(key) {
            if value.starts_with('~') && !(value == "~" || value.starts_with("~/")) {
                return false;
            }
        }
    }
    true
}

/// The entries of a YAML mapping read through the store, or None when
/// Python could read it otherwise (not a mapping, a repeated key).
fn mapping(value: Canon) -> Option<Vec<(String, Canon)>> {
    let Canon::Map(items) = value else {
        return None;
    };
    let mut out: Vec<(String, Canon)> = Vec::new();
    for (key, value) in items {
        let Canon::Str(key) = key else {
            continue;
        };
        if out.iter().any(|(seen, _)| *seen == key) {
            return None;
        }
        out.push((key, value));
    }
    Some(out)
}

/// `machine.role() == "personal"`: no `role` key, or the text `personal`.
/// Python writes any other role into the bundle and the event row (or
/// refuses a corporate one), so those go to Python. None when Python could
/// fail reading the file.
fn personal(store: &careerbrew_vault::store::Store, root: &Path) -> Option<bool> {
    let info = store
        .read_yaml(&root.join("machine.yaml"), Canon::Map(Vec::new()), true)
        .ok()?;
    let info = mapping(info)?;
    Some(info.iter().all(|(key, value)| {
        key != "role" || matches!(value, Canon::Str(role) if role == "personal")
    }))
}

/// `calendar.now_utc().isoformat(timespec="seconds")` for a pinned
/// `CAREERBREW_NOW` with an offset; None for any other text.
fn pinned_at(value: &str) -> Option<String> {
    let at = careerbrew_vault::clock::aware_at(value)?;
    let utc = at.with_timezone(&chrono::Utc);
    Some(utc.format("%Y-%m-%dT%H:%M:%S+00:00").to_string())
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Python's `Path(env).expanduser()` for the pairing key path, or None for
/// a form this port does not resolve.
fn pair_key_path(home: &str) -> Option<PathBuf> {
    match std::env::var("CAREERBREW_PAIR_KEY_FILE") {
        Ok(value) if !value.is_empty() => {
            let path = crate::events::expand_user(&value, Some(home.to_owned()))?;
            Some(PathBuf::from(path))
        }
        _ => Some(PathBuf::from(home).join(".config/careerbrew/pair.key")),
    }
}

/// The `sync.export` row Python's `events.emit` appends, keys sorted.
fn export_row() -> String {
    let mut out = String::from(
        "{\"event\": \"sync.export\", \"source_kind\": \"personal\", \"status\": \"ok\", \"ts\": ",
    );
    crate::render::py_string(&crate::events::stamp(now_secs()), &mut out);
    out.push_str(", \"v\": ");
    crate::render::py_string(crate::events::version(), &mut out);
    out.push_str("}\n");
    out
}

const PAIR_KEY_RECOVERY: &str = "could not read the pairing key; check the pairing key file or restore it from your password manager";
const WRONG_BUNDLE_KEY: &str = "bundle does not decrypt (wrong pairing key, or the file changed)";

/// The transfer format keeps the mapping order used by Python's JSON encoder.
fn bundle_json(value: &Canon) -> Option<String> {
    match value {
        Canon::Date(_) | Canon::DateTime(_) => None,
        Canon::Map(items) => {
            let entries = items
                .iter()
                .map(|(key, value)| {
                    let Canon::Str(key) = key else {
                        return None;
                    };
                    Some(format!(
                        "{}: {}",
                        bundle_json(&Canon::Str(key.clone()))?,
                        bundle_json(value)?
                    ))
                })
                .collect::<Option<Vec<_>>>()?;
            Some(format!("{{{}}}", entries.join(", ")))
        }
        Canon::List(items) => {
            let items = items.iter().map(bundle_json).collect::<Option<Vec<_>>>()?;
            Some(format!("[{}]", items.join(", ")))
        }
        _ => careerbrew_vault::json_yaml::json_compact_python(value).ok(),
    }
}

fn read_pairing_key(path: &Path) -> Option<String> {
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let raw = std::fs::read_to_string(path).ok()?;
    let key = raw.trim();
    (key.len() == 44
        && key.ends_with('=')
        && key.as_bytes()[..43]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'+' | b'/')))
    .then(|| key.replace('+', "-").replace('/', "_"))
}

fn save_bundle(path: &Path, token: &[u8]) -> bool {
    let regular = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta.is_file() && !meta.permissions().readonly(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    };
    regular
        && path.parent().is_some_and(|parent| {
            let Ok(mut staging) = tempfile::NamedTempFile::new_in(parent) else {
                return false;
            };
            staging.write_all(token).is_ok() && staging.persist(path).is_ok()
        })
}

const NOT_PAIRED: &str = "this machine is not paired (fix: `careerbrew pair init` on one machine, `pair join <key>` on the other)";

fn export(file: &str, ctx: &Ctx) -> Option<Outcome> {
    // The output line goes through `privacy.redact`.
    if !env_is_plain() {
        return None;
    }
    let terms = ctx.say_terms()?;
    if file.is_empty() || file.chars().any(char::is_control) {
        return None;
    }
    let root_text = ctx.root.to_str()?;
    if !root_text.starts_with('/') {
        return None;
    }
    let home = std::env::var("HOME").ok()?;
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    // `sync.export`: the role, then the bundle path, then the settings,
    // then the clock, then the pairing key, as Python reads them.
    if corporate(&store, &ctx.root)? {
        return ctx.python_error("sync.export", "syncerror",
            "corporate data stays on the corporate machine: sync export is personal → corporate only");
    }
    if !personal(&store, &ctx.root)? {
        return None;
    }
    // Use the expanded destination for both the check and the write.
    let expanded = crate::events::expand_user(file, Some(home.clone()))?;
    let requested: PathBuf = Path::new(&expanded).components().collect();
    let dest = std::env::current_dir().ok()?.join(requested);
    let dest = careerbrew_vault::keyfile::file_destination(&dest).ok()?;
    if careerbrew_vault::keyfile::require_outside_data_root(&dest, &ctx.root).is_err() {
        return ctx.python_error(
            "sync.export",
            "valueerror",
            "sync bundle must be outside the data folder",
        );
    }
    let settings = store
        .read_yaml(
            &ctx.root.join("settings.yaml"),
            Canon::Map(Vec::new()),
            true,
        )
        .ok()?;
    let settings = mapping(settings)?;
    let picked: Vec<(Canon, Canon)> = SETTINGS_KEYS
        .iter()
        .filter_map(|key| settings.iter().find(|(name, _)| name == key))
        .map(|(key, value)| (Canon::Str(key.clone()), value.clone()))
        .collect();
    let count = picked.len();
    let payload = bundle_json(&Canon::Map(picked))?;
    super::rust16::pin_naive_clock(&ctx.root)?;
    let at = match careerbrew_vault::clock::read() {
        Ok(value) if !value.is_empty() => pinned_at(&value)?,
        Ok(_) => return None,
        Err(std::env::VarError::NotPresent) => {
            // Python reads the settings zone. A valid zone does not change
            // the instant that goes into the UTC bundle stamp.
            super::rust16::zone_settings(&ctx.root)?;
            let stamp = crate::events::stamp(now_secs());
            format!("{}+00:00", stamp.strip_suffix('Z')?)
        }
        Err(_) => return None,
    };
    let pair = pair_key_path(&home)?;
    if careerbrew_vault::keyfile::require_outside_data_root(&pair, &ctx.root).is_err() {
        return ctx.python_error(
            "sync.export",
            "valueerror",
            "pairing key must be outside the data folder",
        );
    }
    if matches!(pair.try_exists(), Ok(false)) {
        return ctx.python_error("sync.export", "syncerror", NOT_PAIRED);
    }
    let Some(key) = read_pairing_key(&pair) else {
        return ctx.python_error("sync.export", "valueerror", PAIR_KEY_RECOVERY);
    };
    let plaintext = format!(
        "{{\"from\": \"personal\", \"at\": \"{at}\", \"payload\": {{\"settings\": {payload}}}}}"
    );
    let Ok(sealed) = careerbrew_vault::seal(&key, plaintext.as_bytes()) else {
        return ctx.python_error("sync.export", "valueerror", PAIR_KEY_RECOVERY);
    };
    let token = sealed.strip_prefix(careerbrew_vault::MAGIC)?;
    if !save_bundle(&dest, token) {
        return ctx.python_error(
            "sync.export",
            "oserror",
            "could not save the sync bundle; choose a writable file outside the data folder",
        );
    }
    if std::env::var("CAREERBREW_EVENTS").as_deref() != Ok("off") {
        let logs = ctx.root.join("logs");
        if std::fs::create_dir_all(&logs).is_ok() {
            if let Ok(mut log) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(logs.join("events.jsonl"))
            {
                let _ = log.write_all(export_row().as_bytes());
            }
        }
    }
    Some(Outcome {
        stdout: say_text(
            &format!(
                "exported from personal machine: level=settings items={} -> {file}",
                count
            ),
            &terms,
        ),
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

/// Read a mapping with distinct text keys.
fn strict_map(value: &Canon) -> Option<Vec<(&str, &Canon)>> {
    let Canon::Map(items) = value else {
        return None;
    };
    let mut out: Vec<(&str, &Canon)> = Vec::new();
    for (key, value) in items {
        let Canon::Str(key) = key else {
            return None;
        };
        if out.iter().any(|(seen, _)| *seen == key) {
            return None;
        }
        out.push((key, value));
    }
    Some(out)
}

fn field<'a>(items: &[(&str, &'a Canon)], name: &str) -> Option<&'a Canon> {
    items
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, value)| *value)
}

/// `machine.role() == "corporate"`, or None when Python could fail or read
/// `machine.yaml` otherwise.
fn corporate(store: &careerbrew_vault::store::Store, root: &Path) -> Option<bool> {
    let info = store
        .read_yaml(&root.join("machine.yaml"), Canon::Map(Vec::new()), true)
        .ok()?;
    let items = mapping(info)?;
    Some(items.iter().any(|(key, value)| {
        key == "role" && matches!(value, Canon::Str(role) if role == "corporate")
    }))
}

/// The `sync.import` row Python's `events.emit` appends, keys sorted.
fn import_row(items: usize) -> String {
    let mut out =
        format!("{{\"event\": \"sync.import\", \"items\": {items}, \"status\": \"ok\", \"ts\": ");
    crate::render::py_string(&crate::events::stamp(now_secs()), &mut out);
    out.push_str(", \"v\": ");
    crate::render::py_string(crate::events::version(), &mut out);
    out.push_str("}\n");
    out
}

fn import(file: &str, ctx: &Ctx) -> Option<Outcome> {
    // The output lines go through `privacy.redact`. A plugin can add a
    // ladder: Python reads it.
    if !env_is_plain() {
        return None;
    }
    let root_text = ctx.root.to_str()?;
    if !root_text.starts_with('/') {
        return None;
    }
    let home = std::env::var("HOME").ok()?;
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    // `sync._fernet()`: the pairing key, outside the data folder, in the
    // form `Fernet.generate_key` writes.
    let pair = pair_key_path(&home)?;
    if careerbrew_vault::keyfile::require_outside_data_root(&pair, &ctx.root).is_err() {
        return ctx.python_error(
            "sync.import",
            "valueerror",
            "pairing key must be outside the data folder",
        );
    }
    if matches!(pair.try_exists(), Ok(false)) {
        return ctx.python_error("sync.import", "syncerror", NOT_PAIRED);
    }
    let Some(key) = read_pairing_key(&pair) else {
        return ctx.python_error("sync.import", "valueerror", PAIR_KEY_RECOVERY);
    };
    let source = Path::new(file);
    let Ok(raw) = std::fs::metadata(source).and_then(|meta| {
        if meta.is_file() {
            std::fs::read(source)
        } else {
            Err(std::io::ErrorKind::InvalidInput.into())
        }
    }) else {
        return ctx.python_error(
            "sync.import",
            "oserror",
            "could not open the sync bundle; choose a readable bundle file",
        );
    };
    let mut sealed = careerbrew_vault::MAGIC.to_vec();
    sealed.extend_from_slice(&raw);
    let Ok(plain) = careerbrew_vault::open(Some(&key), &sealed) else {
        return ctx.python_error("sync.import", "syncerror", WRONG_BUNDLE_KEY);
    };
    // `json.loads` reads bytes as UTF-8 only when the first two bytes are
    // not zero and there is no byte-order mark: an object starts with `{`.
    if plain.first() != Some(&b'{') || plain.get(1).is_none_or(|b| *b == 0) {
        return None;
    }
    let text = String::from_utf8(plain).ok()?;
    let bundle = careerbrew_vault::json_yaml::json_read(&text).ok()?;
    let bundle = strict_map(&bundle)?;
    if matches!(field(&bundle,"kind"),Some(Canon::Str(kind)) if kind=="lesson-scores") {
        return ctx.python_error(
            "sync.import",
            "syncerror",
            "Use careerbrew sync import --scores <file> for lesson scores.",
        );
    }
    let Some(Canon::Str(from)) = field(&bundle, "from") else {
        return None;
    };
    let payload = strict_map(field(&bundle, "payload")?)?;
    let here = if corporate(&store, &ctx.root)? {
        "corporate"
    } else if personal(&store, &ctx.root)? {
        "personal"
    } else {
        return None;
    };
    if from == here {
        return ctx.python_error("sync.import", "syncerror",
            &format!("bundle comes from another {here} machine; sync runs between a corporate and a personal machine"));
    }
    if here == "personal" {
        return ctx.python_error(
            "sync.import",
            "syncerror",
            "refusing a corporate bundle: corporate data stays on the corporate machine",
        );
    }
    if payload.iter().any(|(key, _)| *key != "settings") {
        return ctx.python_error(
            "sync.import",
            "syncerror",
            "refusing personal data on a corporate machine",
        );
    }
    let incoming = match field(&payload, "settings") {
        None | Some(Canon::Null) => Vec::new(),
        Some(value @ Canon::Map(_)) => strict_map(value)?,
        Some(_) => return None,
    };
    if let Err(message) = careerbrew_vault::settings::rewrite_preflight(&ctx.root, &store)? {
        return Some(super::rust05::settings_refusal(message));
    }
    let terms = ctx.say_terms()?;
    let text_of = |name: &str| match field(&incoming, name) {
        Some(Canon::Str(value)) if value.chars().count() <= 64 => Some(value.as_str()),
        _ => None,
    };
    let plugins = super::machine_facts::plugins()?;
    let ladders = super::machine_facts::ladders(ctx, &plugins)?;
    let levels_of = |id: &str| ladders.get(id)?.get("levels")?.as_array();
    // Refuses unreadable settings before the lock file exists.
    super::rust05::editable_settings(&ctx.root, &store)?;
    let path = ctx.root.join("settings.yaml");
    let safe = match std::fs::symlink_metadata(&path) {
        Ok(meta) => meta.is_file(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    };
    let failed = || {
        ctx.python_error(
            "sync.import",
            "oserror",
            "could not save settings.yaml; check the settings file and local data key",
        )
    };
    if !safe {
        return failed();
    }
    // Read again under the lock the other settings writers take, so a setting
    // saved while this command worked stays (#3142).
    let merge = || -> Option<Option<usize>> {
        let mut pairs = super::rust05::editable_settings(&ctx.root, &store)?;
        let mut applied: Vec<(&str, String)> = Vec::new();
        if let Some(ladder) = text_of("ladder").filter(|id| levels_of(id).is_some()) {
            applied.push(("ladder", ladder.to_owned()));
        }
        let ladder_id = match applied.first() {
            Some((_, id)) => id.clone(),
            None => match super::rust24::get(&pairs, "ladder") {
                Some(Canon::Str(value)) => value.clone(),
                Some(_) => return None,
                None => match ctx.team_layers()?.get("ladder") {
                    Some((Canon::Str(id), _)) => id.clone(),
                    Some(_) => return None,
                    None => "generic-swe".to_owned(),
                },
            },
        };
        if let (Some(levels), Some(level)) = (levels_of(&ladder_id), text_of("target_level")) {
            if levels.iter().any(|known| known.as_str() == Some(level)) {
                applied.push(("target_level", level.to_owned()));
            }
        }
        for (key, value) in &applied {
            super::rust24::put(&mut pairs, key, Canon::Str(value.clone()));
        }
        let yaml = crate::pyyaml::safe_dump(&Canon::Map(pairs))?;
        Some(
            store
                .write_text(&path, &yaml)
                .is_ok()
                .then_some(applied.len()),
        )
    };
    let added = match careerbrew_vault::lock::with_lock(&path, merge) {
        Ok(merged) => match merged? {
            Some(added) => added,
            None => return failed(),
        },
        Err(_) => return failed(),
    };
    let ignored = incoming.len() - added;
    if std::env::var("CAREERBREW_EVENTS").as_deref() != Ok("off") {
        let logs = ctx.root.join("logs");
        if std::fs::create_dir_all(&logs).is_ok() {
            if let Ok(mut log) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(logs.join("events.jsonl"))
            {
                let _ = log.write_all(import_row(added).as_bytes());
            }
        }
    }
    let mut stdout = say_text(
        &format!("imported bundle from {from} machine: {added} new record(s)"),
        &terms,
    );
    if ignored > 0 {
        stdout.push_str(&say_text(
            &format!("ignored {ignored} setting(s): only a known ladder and one of its levels are accepted on a corporate machine"),
            &terms,
        ));
    }
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}
