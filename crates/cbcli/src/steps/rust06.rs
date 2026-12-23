//! Native personal-to-corporate settings transfer and encrypted backups.
//!
//! Restore verifies the backup and checks all member targets before writing.
//! Corporate backups require local destinations and corporate restores reject
//! job-hunt records and mark the destination's role before publishing records.
use super::{say_text, Ctx};
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust06.rs`.
pub const COMMANDS: &[&str] = &[
    "sync.export",
    "sync.import",
    "backup.restore",
    "backup.create",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-06",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    match name {
        "sync.export" => export(args.text("file")?, ctx),
        "sync.import" => import(args.text("file")?, ctx),
        "backup.restore" => restore(args.text("file")?, args.text("dest")?, ctx),
        "backup.create" => create(ctx),
        _ => None,
    }
}

/// `sync.SETTINGS_KEYS`, in Python's order.
const SETTINGS_KEYS: &[&str] = &["ladder", "target_level"];

/// True when `pathlib.Path` prints `path` unchanged (a private copy of the
/// `routed` rule).
fn plain_path(path: &str) -> bool {
    !(path.contains("//")
        || path.contains("/./")
        || path.starts_with("./")
        || path.ends_with("/.")
        || (path.len() > 1 && path.ends_with('/'))
        || path == ".")
}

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
    let at = chrono::DateTime::parse_from_rfc3339(value).ok()?;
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
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
    .then(|| key.to_owned())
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
    // Python writes to the path as typed but checks it with `~` expanded;
    // a relative path depends on the working folder. Both go to Python.
    // Python expands `~` before it checks the path: it goes to Python.
    if file.starts_with('~') || !plain_path(file) {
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
    let dest = std::env::current_dir().ok()?.join(file);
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
    let at = match std::env::var("CAREERBREW_NOW") {
        Ok(value) if !value.is_empty() => pinned_at(&value)?,
        Ok(_) => return None,
        Err(_) => {
            // Unpinned, Python reads the `timezone` setting first, and an
            // unknown zone is an error there.
            if settings.iter().any(|(name, _)| name == "timezone") {
                return None;
            }
            let stamp = crate::events::stamp(now_secs());
            format!("{}+00:00", stamp.strip_suffix('Z')?)
        }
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
    let terms = ctx.say_terms()?;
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
    let text_of = |name: &str| match field(&incoming, name) {
        Some(Canon::Str(value)) if value.chars().count() <= 64 => Some(value.as_str()),
        _ => None,
    };
    let plugins = super::machine_facts::plugins()?;
    let ladders = super::machine_facts::ladders(ctx, &plugins)?;
    let levels_of = |id: &str| ladders.get(id)?.get("levels")?.as_array();
    let settings = store
        .read_text(&ctx.root.join("settings.yaml"), Some(""), false)
        .ok()??;
    let mut pairs = match careerbrew_vault::json_yaml::settings_for_sync(&settings).ok()? {
        Canon::Map(items) => items,
        Canon::Null => Vec::new(),
        _ => super::rust05::editable_settings(&ctx.root, &store)?,
    };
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
    let added = applied.len();
    let ignored = incoming.len() - added;
    let path = ctx.root.join("settings.yaml");
    let safe = match std::fs::symlink_metadata(&path) {
        Ok(meta) => meta.is_file(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    };
    if !safe || store.write_text(&path, &yaml).is_err() {
        return ctx.python_error(
            "sync.import",
            "oserror",
            "could not save settings.yaml; check the settings file and local data key",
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

/// True for an absolute path that `pathlib` prints unchanged and that holds
/// no `.` or `..` part, so Python's `resolve()` only follows links.
fn plain_absolute(path: &str) -> bool {
    path.starts_with('/')
        && path != "/"
        && plain_path(path)
        && !path.split('/').any(|part| part == "." || part == "..")
}

/// `Path.resolve()` (not strict) for a plain absolute path: the real path
/// of its longest existing part, then the missing parts as given. None on
/// any error other than a missing part.
fn resolve_plain(path: &Path) -> Option<PathBuf> {
    let mut base = path.to_path_buf();
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    loop {
        match std::fs::canonicalize(&base) {
            Ok(mut out) => {
                for part in rest.iter().rev() {
                    out.push(part);
                }
                return Some(out);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                rest.push(base.file_name()?.to_owned());
                base = base.parent()?.to_path_buf();
            }
            Err(_) => return None,
        }
    }
}

/// Every regular file under `dir` (relative to `base`) with its mode; None
/// on anything else (a link, a special file, a non-UTF-8 name).
fn tree_files(base: &Path, dir: &Path, out: &mut Vec<(PathBuf, u32)>) -> Option<()> {
    for entry in std::fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        path.file_name()?.to_str()?;
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if meta.is_dir() {
            tree_files(base, &path, out)?;
        } else if meta.file_type().is_file() {
            out.push((
                path.strip_prefix(base).ok()?.to_path_buf(),
                meta.permissions().mode() & 0o7777,
            ));
        } else {
            return None;
        }
    }
    Some(())
}

/// The mode `tarfile`'s `data` filter gives a regular file.
fn data_filter_mode(mode: u32) -> u32 {
    let mut mode = mode & 0o755;
    if mode & 0o100 == 0 {
        mode &= !0o111;
    }
    mode | 0o600
}

/// A private scratch folder for the trial extraction, removed on drop.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch_dir() -> Option<Scratch> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "careerbrew-native-restore-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir(&path).ok()?;
    let scratch = Scratch(path);
    std::fs::set_permissions(&scratch.0, std::fs::Permissions::from_mode(0o700)).ok()?;
    Some(scratch)
}

/// True when writing a member at `target` cannot fail on the path's shape:
/// every folder from `dest` down is missing, or a folder (never a link)
/// this process (`me`) owns and may write, and the file itself is missing
/// or a regular file it owns and may write.
fn member_target_ok(dest: &Path, target: &Path, me: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(relative) = target.strip_prefix(dest) else {
        return false;
    };
    // A folder a member is written into must be one this process may
    // write and search, or a later member could fail after earlier ones.
    let open_dir = |meta: &std::fs::Metadata| {
        meta.is_dir() && meta.uid() == me && meta.permissions().mode() & 0o300 == 0o300
    };
    match std::fs::symlink_metadata(dest) {
        Ok(meta) if open_dir(&meta) => {}
        Ok(_) => return false,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
        Err(_) => return false,
    }
    let parts: Vec<_> = relative.components().collect();
    let mut path = dest.to_path_buf();
    for (at, part) in parts.iter().enumerate() {
        path.push(part);
        let last = at + 1 == parts.len();
        match std::fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
            Err(_) => return false,
            Ok(meta) if meta.file_type().is_symlink() => return false,
            Ok(meta) if !last => {
                if !open_dir(&meta) {
                    return false;
                }
            }
            Ok(meta) => {
                return meta.file_type().is_file()
                    && meta.uid() == me
                    && meta.permissions().mode() & 0o200 != 0;
            }
        }
    }
    false
}

/// True when Python's `verify` fails on the bytes alone, before it reads a
/// key: empty, a length that is not a multiple of 4, or a byte that is not
/// base64.
fn not_a_token(bytes: &[u8]) -> bool {
    bytes.is_empty()
        || !bytes.len().is_multiple_of(4)
        || !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"+/-_=".contains(b))
}

/// The `backup.restore` row Python's `events.emit` appends, keys sorted.
fn restore_row(files: usize) -> String {
    let mut out = format!(
        "{{\"event\": \"backup.restore\", \"files\": {files}, \"status\": \"ok\", \"ts\": "
    );
    crate::render::py_string(&crate::events::stamp(now_secs()), &mut out);
    out.push_str(", \"v\": ");
    crate::render::py_string(crate::events::version(), &mut out);
    out.push_str("}\n");
    out
}

fn backup_error(
    ctx: &Ctx,
    archive: &Path,
    error: careerbrew_vault::backup::BackupError,
) -> Option<Outcome> {
    use careerbrew_vault::backup::BackupError;
    let class = error.python_kind().to_ascii_lowercase();
    match error {
        BackupError::Io | BackupError::ReadArchive | BackupError::InvalidNames => ctx.python_error(
            "backup.restore",
            &class,
            "could not read the backup archive; verify it and choose a readable backup file",
        ),
        _ => ctx.python_error("backup.restore", &class, &error.message(archive)),
    }
}

fn restore(file: &str, dest: &str, ctx: &Ctx) -> Option<Outcome> {
    use std::os::unix::fs::MetadataExt;
    // The output lines go through `privacy.redact`.
    if !env_is_plain() {
        return None;
    }
    let terms = ctx.say_terms()?;
    // A relative path starts at the working folder. Python expands a `~` in
    // the destination only.
    let cwd = std::env::current_dir().ok()?;
    let absolute = |path: &str| match path {
        "" => None,
        path if path.starts_with('/') => Some(path.to_owned()),
        path => Some(format!("{}/{path}", cwd.to_str()?)),
    };
    let shown = dest;
    let shown_file = file;
    let file = absolute(file)?;
    let file = file.as_str();
    let dest = absolute(&crate::events::expand_user(
        dest,
        std::env::var("HOME").ok(),
    )?)?;
    let dest = dest.as_str();
    if !plain_absolute(file) || !plain_absolute(dest) {
        return None;
    }
    let root_text = ctx.root.to_str()?;
    if !root_text.starts_with('/') {
        return None;
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    use careerbrew_vault::backup::Role;
    let is_corporate = corporate(&store, &ctx.root)?;
    let role = if is_corporate {
        let cloud = vault.cloud_synced(Path::new(dest));
        if !cloud.is_empty() {
            return ctx.python_error("backup.restore", "runtimeerror",
                &format!("restore destination is in a cloud-synced folder ({cloud}); choose a local folder on a corporate machine"));
        }
        Role::Corporate
    } else {
        Role::Personal
    };
    let backup = Path::new(file);
    if matches!(std::fs::metadata(backup), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
    {
        if shown_file.contains(['\'', '\\']) || shown_file.chars().any(char::is_control) {
            return None;
        }
        return ctx.python_error(
            "backup.restore",
            "filenotfounderror",
            &format!("[Errno 2] No such file or directory: '{shown_file}'"),
        );
    }
    let Ok(bytes) = std::fs::metadata(backup).and_then(|meta| {
        if meta.is_file() {
            std::fs::read(backup)
        } else {
            Err(std::io::ErrorKind::InvalidInput.into())
        }
    }) else {
        return ctx.python_error(
            "backup.restore",
            "oserror",
            "could not read the backup archive; choose a readable backup file",
        );
    };
    if not_a_token(&bytes) {
        return backup_error(
            ctx,
            backup,
            careerbrew_vault::backup::BackupError::Verification,
        );
    }
    let failed_dest = || {
        ctx.python_error("backup.restore", "oserror",
        "could not restore into the destination; choose a writable local folder with no conflicting files")
    };
    let Some(resolved) = resolve_plain(Path::new(dest)) else {
        return failed_dest();
    };
    let root = std::fs::canonicalize(&ctx.root).ok()?;
    // An overlapping tree can replace the sources used to redact the result.
    if root.starts_with(&resolved) || resolved.starts_with(&root) {
        return None;
    }
    match std::fs::symlink_metadata(&resolved) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return failed_dest(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return failed_dest(),
    }
    // A trial extraction proves the archive's names, member types and
    // layout (no file where another member needs a folder) before the
    // destination is touched.
    let scratch = scratch_dir()?;
    let me = std::fs::metadata(&scratch.0).ok()?.uid();
    let trial = scratch.0.join("trial");
    let restore_into = |target: &Path| {
        careerbrew_vault::backup::restore(backup, target, &vault.key_file, &ctx.root, role)
    };
    let count = match restore_into(&trial) {
        Ok(count) => count,
        Err(error) => return backup_error(ctx, backup, error),
    };
    let mut files = Vec::new();
    tree_files(&trial, &trial, &mut files)?;
    // Two members with one name: Python writes both; leave it to Python.
    if files.len() != count {
        return None;
    }
    for (relative, _) in &files {
        let parts = relative.components().count();
        if relative
            .ancestors()
            .any(|part| resolved.join(part).is_symlink())
        {
            return ctx.python_error("backup.restore", "runtimeerror",
                &format!("restore destination holds a link on the path of {parts}-part file name(s); remove the link or choose an empty folder; nothing restored"));
        }
        if !member_target_ok(&resolved, &resolved.join(relative), me) {
            return failed_dest();
        }
    }
    if is_corporate {
        let marker = resolved.join("machine.yaml");
        let info = store
            .read_yaml(&ctx.root.join("machine.yaml"), Canon::Null, false)
            .ok()?;
        let yaml = crate::pyyaml::safe_dump(&info)?;
        // Stamp the destination before publishing any corporate records.
        match std::fs::symlink_metadata(&marker) {
            Ok(meta) if meta.is_file() && corporate(&store, &resolved) == Some(true) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if std::fs::create_dir_all(&resolved).is_err()
                    || store.write_text(&marker, &yaml).is_err()
                {
                    return failed_dest();
                }
            }
            _ => return ctx.python_error(
                "backup.restore",
                "roleerror",
                "choose a local restore folder with a corporate machine role or no machine.yaml",
            ),
        }
    }
    match restore_into(&resolved) {
        Ok(written) if written == count => {}
        Ok(_) => return failed_dest(),
        Err(error) => return backup_error(ctx, backup, error),
    }
    for (relative, mode) in &files {
        if std::fs::set_permissions(
            resolved.join(relative),
            std::fs::Permissions::from_mode(data_filter_mode(*mode)),
        )
        .is_err()
        {
            return failed_dest();
        }
    }
    drop(scratch);
    if std::env::var("CAREERBREW_EVENTS").as_deref() != Ok("off") {
        let logs = ctx.root.join("logs");
        if std::fs::create_dir_all(&logs).is_ok() {
            if let Ok(mut log) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(logs.join("events.jsonl"))
            {
                let _ = log.write_all(restore_row(count).as_bytes());
            }
        }
    }
    Some(Outcome {
        stdout: say_text(&format!("restored {count} file(s) to {shown}"), &terms)
            + &say_text(
                "the machine role is not part of a backup: a folder restored on a corporate machine is marked corporate; check with `CAREERBREW_HOME=<folder> careerbrew machine show`",
                &terms,
            ),
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

/// The `backup.create` row Python's `events.emit` appends, keys sorted.
fn create_row(targets: usize) -> String {
    let mut out = format!(
        "{{\"event\": \"backup.create\", \"status\": \"ok\", \"targets\": {targets}, \"ts\": "
    );
    crate::render::py_string(&crate::events::stamp(now_secs()), &mut out);
    out.push_str(", \"v\": ");
    crate::render::py_string(crate::events::version(), &mut out);
    out.push_str("}\n");
    out
}

/// `backup.configured_targets()` for the forms this port reads: the
/// `CAREERBREW_BACKUP_DIRS` list, else `settings.yaml`'s `backup_targets`
/// (a list of text), else `~/Backups/careerbrew`, with a leading `~`
/// expanded. Every target must then be a plain absolute path;
/// `backup_icloud: true` refuses.
fn backup_targets(store: &careerbrew_vault::store::Store, root: &Path) -> Option<Vec<String>> {
    let settings = store
        .read_yaml(&root.join("settings.yaml"), Canon::Null, true)
        .ok()?;
    let settings = match settings {
        Canon::Null => Vec::new(),
        Canon::List(items) if items.is_empty() => Vec::new(),
        other => mapping(other)?,
    };
    let field = |name: &str| {
        settings
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    };
    match field("backup_icloud") {
        None | Some(Canon::Bool(false)) | Some(Canon::Null) => {}
        _ => return None,
    }
    let mut out: Vec<String> = match field("backup_targets") {
        None | Some(Canon::Null) => Vec::new(),
        Some(Canon::List(items)) => items
            .iter()
            .map(|item| match item {
                Canon::Str(text) => Some(text.clone()),
                _ => None,
            })
            .collect::<Option<_>>()?,
        Some(_) => return None,
    };
    if out.is_empty() {
        out = vec![format!(
            "{}/Backups/careerbrew",
            std::env::var("HOME").ok()?
        )];
    }
    match std::env::var("CAREERBREW_BACKUP_DIRS") {
        Ok(value) if !value.is_empty() => {
            out = value.split(':').map(str::to_owned).collect();
        }
        Ok(_) | Err(std::env::VarError::NotPresent) => {}
        Err(_) => return None,
    }
    // `os.path.expanduser`. A `~user` path goes to Python.
    let home = std::env::var("HOME").ok();
    let out: Vec<String> = out
        .iter()
        .map(|target| crate::events::expand_user(target, home.clone()))
        .collect::<Option<_>>()?;
    for (at, target) in out.iter().enumerate() {
        if !plain_absolute(target) || out[..at].contains(target) {
            return None;
        }
    }
    Some(out)
}

/// The UTC wall clock as Python's `strftime("%Y%m%dT%H%M%S%fZ")`.
fn wall_stamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs() as i64;
    let micros = now.subsec_micros();
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}{micros:06}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

fn create(ctx: &Ctx) -> Option<Outcome> {
    // The output lines go through `privacy.redact`; a plugin's policy may
    // limit the targets.
    if !env_is_plain() {
        return None;
    }
    let terms = ctx.say_terms()?;
    if !plain_absolute(ctx.root.to_str()?) {
        return None;
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let corporate = corporate(&store, &ctx.root)?;
    let mut targets = backup_targets(&store, &ctx.root)?;
    if corporate {
        for target in &targets {
            let cloud = vault.cloud_synced(Path::new(target));
            if !cloud.is_empty() {
                return ctx.python_error("backup.create", "runtimeerror", &format!(
                    "backup target is in a cloud-synced folder ({cloud}); corporate data stays on this machine (fix: set backup_targets with `careerbrew data edit settings.yaml` to a local folder)"));
            }
        }
    }
    let policy = careerbrew_setup::plugins::effective_policy().ok()?;
    let allowed = policy.get("backup_targets")?;
    if !allowed.is_null() {
        let allowed = allowed.as_array()?;
        targets.retain(|path| allowed.iter().any(|target| target == path));
        if targets.is_empty() {
            return super::said(super::rust14::cli_error(ctx, "backup.create", "runtimeerror",
                "no backup target allowed by plugin policy (fix: add a target the policy lists with `careerbrew data edit settings.yaml`)"),
                &terms, super::Said::One);
        }
    }
    let root = std::fs::canonicalize(&ctx.root).ok()?;
    let mut paths = Vec::new();
    for target in &targets {
        let resolved = resolve_plain(Path::new(target))?;
        // Inside the data root is Python's error; a data root inside a
        // target is left to Python too.
        if resolved.starts_with(&root) {
            return ctx.python_error(
                "backup.create",
                "valueerror",
                "backup target must be outside the data folder",
            );
        }
        if root.starts_with(&resolved) {
            return None;
        }
        match std::fs::symlink_metadata(&resolved) {
            Ok(meta) if meta.is_dir() => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            _ => return ctx.python_error(
                "backup.create",
                "oserror",
                "could not use the backup target; choose a writable folder outside the data folder",
            ),
        }
        paths.push(PathBuf::from(target));
    }
    // Only regular files and folders with text names: a link or a special
    // file could be walked or skipped otherwise.
    let mut files = Vec::new();
    tree_files(&root, &root, &mut files)?;
    let written =
        match careerbrew_vault::backup::create(&ctx.root, &vault.key_file, &paths, &wall_stamp()) {
            Ok(written) => written,
            Err(error) => return ctx.python_error(
                "backup.create",
                &error.python_kind().to_ascii_lowercase(),
                "could not write or verify the backup; check the destination and local data key",
            ),
        };
    if std::env::var("CAREERBREW_EVENTS").as_deref() != Ok("off") {
        let logs = ctx.root.join("logs");
        if std::fs::create_dir_all(&logs).is_ok() {
            if let Ok(mut log) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(logs.join("events.jsonl"))
            {
                let _ = log.write_all(create_row(written.len()).as_bytes());
            }
        }
    }
    let mut stdout = String::new();
    for path in &written {
        stdout.push_str(&say_text(
            &format!("backup written and verified: {}", path.display()),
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
