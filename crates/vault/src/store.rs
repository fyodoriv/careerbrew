//! Component-only storage readers and writers, composed over the existing
//! codec, key, atomic-write and advisory-lock providers.
//!
//! `Store` borrows an invocation-scoped key provider. No state survives a
//! call, no production route selects it, and readers never take a write lock.

use crate::atomic::{self, StoreError};
use crate::canon::Canon;
use crate::json_yaml::{self, json_line};
use crate::lock;
use careerbrew_policy::text::{splitlines, strip};
use std::fs::OpenOptions;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

/// Python's `Path.resolve()`: a relative path starts at the working folder and
/// each link is followed as it is met, so a later `..` leaves the link's
/// target. A missing part stays as written. None after a loop of links.
pub fn resolve(path: &Path) -> Option<PathBuf> {
    let parts = |path: &Path| -> Vec<std::ffi::OsString> {
        path.components()
            .map(|part| part.as_os_str().to_owned())
            .collect()
    };
    let mut done = std::env::current_dir().ok()?;
    let mut todo: std::collections::VecDeque<_> = parts(path).into();
    let mut links = 0;
    while let Some(part) = todo.pop_front() {
        match part.to_str() {
            Some("/") => done = PathBuf::from("/"),
            Some(".") => {}
            Some("..") => {
                done.pop();
            }
            _ => {
                let next = done.join(&part);
                match std::fs::read_link(&next) {
                    Ok(target) => {
                        links += 1;
                        if links > 40 {
                            return None;
                        }
                        for part in parts(&target).into_iter().rev() {
                            todo.push_front(part);
                        }
                    }
                    Err(_) => done = next,
                }
            }
        }
    }
    Some(done)
}

/// `resolve`, with the parts that exist spelled as the disk spells them. A
/// caller may hand over a canonical path while the data root is typed in
/// another letter case, or the other way round (macOS).
pub fn on_disk(path: &Path) -> Option<PathBuf> {
    let resolved = resolve(path)?;
    let found = resolved.ancestors().find_map(|part| {
        let real = part.canonicalize().ok()?;
        Some(match resolved.strip_prefix(part).ok()? {
            rest if rest.as_os_str().is_empty() => real,
            rest => real.join(rest),
        })
    });
    Some(found.unwrap_or(resolved))
}

/// Optional synthetic-verification write receipt. The log is invocation-scoped
/// by its explicit path and records paths only, never stored content.
pub(crate) fn trace_write(path: &Path) -> Result<(), StoreError> {
    let Some(trace) = std::env::var_os("CAREERBREW_RUST13_WRITE_TRACE") else {
        return Ok(());
    };
    let mut file = OpenOptions::new().append(true).create(true).open(trace)?;
    writeln!(file, "{}", path.display())?;
    Ok(())
}

/// The key of the keyed proof names: sealed also when records are plain (#673).
const PROOF_ID_KEY: &str = "work/proofs/id.key";

/// The records that hold a secret, a web sign-in token or the proof id key:
/// mode 0600 (#2063, #673).
const TOKEN_FILES: [&str; 3] = ["day/web-token.json", "day/web.json", PROOF_ID_KEY];

/// Narrows token files that another writer left readable by other accounts.
/// A link is followed: the file behind it changes. A failure changes nothing.
pub fn keep_token_files_private(root: &std::path::Path) {
    for name in TOKEN_FILES {
        let path = root.join(name);
        let wide = std::fs::metadata(&path)
            .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o177 != 0);
        if wide {
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
    }
}

pub trait KeyProvider {
    fn load_key(&self, create: bool) -> Result<String, StoreError>;
}

impl<F> KeyProvider for F
where
    F: Fn(bool) -> Result<String, StoreError>,
{
    fn load_key(&self, create: bool) -> Result<String, StoreError> {
        self(create)
    }
}

pub struct Store<'a> {
    pub(crate) root: PathBuf,
    encryption: bool,
    keys: &'a dyn KeyProvider,
}

impl<'a> Store<'a> {
    pub fn new(root: &Path, encryption: bool, keys: &'a dyn KeyProvider) -> Self {
        Self {
            root: root.to_path_buf(),
            encryption,
            keys,
        }
    }

    pub(crate) fn replay_checkout(&self, relative: &Path) -> bool {
        let parts: Vec<_> = relative.components().collect();
        if parts.len() < 5 || parts[0].as_os_str() != "learn" || parts[2].as_os_str() != "replay" {
            return false;
        }
        let number = parts[3].as_os_str().to_string_lossy();
        if number.is_empty()
            || !number.is_ascii()
            || !number.bytes().all(|b| b.is_ascii_digit())
            || number.starts_with('0')
        {
            return false;
        }
        let mut checkout = self.root.to_path_buf();
        for part in &parts[..4] {
            checkout.push(part.as_os_str());
        }
        let git = checkout.join(".git");
        let head = git.join("HEAD");
        !git.is_symlink() && git.is_dir() && !head.is_symlink() && head.is_file()
    }

    pub fn encryption_enabled(&self) -> bool {
        self.encryption && !self.root.join(".plaintext").exists()
    }

    /// `vault.sealable`: a file under the root that is not plaintext by design.
    pub fn sealable(&self, path: &Path) -> bool {
        // The root and the path go through one function. A path that does not
        // resolve (a loop of links) is sealed: never plain text (#2431).
        self.sealable_location(on_disk(path))
    }

    /// A rename replaces the last entry, even if it is a dangling link.
    /// Protect both the old target and the entry that takes its place.
    fn seal_replacement(&self, path: &Path) -> bool {
        self.encryption_enabled()
            && (self.sealable(path)
                || self.sealable_location(
                    path.parent()
                        .and_then(on_disk)
                        .zip(path.file_name())
                        .map(|(dir, name)| dir.join(name)),
                ))
    }

    // After a link is replaced, only the header records that these rows were sealed.
    fn sealed_rows(&self, path: &Path) -> Result<bool, StoreError> {
        if self.encryption_enabled() && self.sealable(path) {
            return Ok(true);
        }
        let mut header = [0; crate::MAGIC.len()];
        let read = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
            .and_then(|mut file| file.read_exact(&mut header));
        match read {
            Ok(()) => Ok(header == crate::MAGIC),
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::UnexpectedEof) => {
                Ok(false)
            }
            // A plaintext append only needs write access. With encryption on,
            // an unreadable header cannot rule out previously sealed rows.
            Err(e) if e.kind() == ErrorKind::PermissionDenied && !self.encryption_enabled() => {
                Ok(false)
            }
            Err(e) => Err(e.into()),
        }
    }

    fn sealable_location(&self, location: Option<PathBuf>) -> bool {
        let (Some(root), Some(found)) = (on_disk(&self.root), location) else {
            return true;
        };
        let Ok(relative) = found.strip_prefix(&root) else {
            return false;
        };
        if relative.components().any(|part| {
            matches!(
                part,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        }) {
            return false;
        }
        let Some(first) = relative.components().next() else {
            return false;
        };
        !matches!(
            first.as_os_str().to_str(),
            // career-ops (issue #712): the career-ops engine reads and writes its folder directly.
            Some("logs" | "out" | ".edit" | "plugins" | "career-ops")
        ) && relative
            .file_name()
            .is_some_and(|name| name != ".plaintext")
            && !self.replay_checkout(relative)
    }

    pub(crate) fn key(&self, create: bool) -> Result<String, StoreError> {
        self.keys.load_key(create)
    }

    pub fn read_bytes(&self, path: &Path, create_key: bool) -> Result<Option<Vec<u8>>, StoreError> {
        Ok(self.read_record(path, create_key)?.map(|(bytes, _)| bytes))
    }

    /// Return opened bytes and whether this exact record was sealed. A sealed
    /// file has no useful physical line number for an editor.
    pub fn read_record(
        &self,
        path: &Path,
        create_key: bool,
    ) -> Result<Option<(Vec<u8>, bool)>, StoreError> {
        let raw = match std::fs::read(path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        if !raw.starts_with(crate::MAGIC) {
            return Ok(Some((raw, false)));
        }
        let key = self.key(create_key)?;
        self.open_sealed_bytes(path, &key, &raw)
            .map(|bytes| Some((bytes, true)))
    }

    /// Open sealed file bytes, retaining appended lines in the root terms file.
    pub(crate) fn open_sealed_bytes(
        &self,
        path: &Path,
        key: &str,
        raw: &[u8],
    ) -> Result<Vec<u8>, StoreError> {
        if self.terms_file(path) {
            return open_terms(key, raw);
        }
        crate::open(Some(key), raw).map_err(|_| StoreError::Vault)
    }

    /// The data root's `sensitive-terms.txt`, as Python's `vault._terms_file`
    /// tells it apart (issue #786).
    fn terms_file(&self, path: &Path) -> bool {
        path.file_name().is_some_and(|name| name == TERMS_FILE)
            && path.parent().and_then(|parent| parent.canonicalize().ok())
                == self.root.canonicalize().ok()
    }

    pub fn read_text(
        &self,
        path: &Path,
        default: Option<&str>,
        create_key: bool,
    ) -> Result<Option<String>, StoreError> {
        self.read_bytes(path, create_key)?
            .map(|bytes| String::from_utf8(bytes).map_err(|_| StoreError::Utf8))
            .transpose()
            .map(|value| value.or_else(|| default.map(str::to_owned)))
    }

    fn read_regular_bytes(path: &Path) -> Result<Vec<u8>, StoreError> {
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        if !file.metadata()?.is_file() {
            return Err(StoreError::Codec("not-regular"));
        }
        let mut raw = Vec::new();
        file.read_to_end(&mut raw)?;
        Ok(raw)
    }

    pub fn read_text_nofollow(&self, path: &Path, create_key: bool) -> Result<String, StoreError> {
        let mut raw = Self::read_regular_bytes(path)?;
        if raw.starts_with(crate::MAGIC) {
            let key = self.key(create_key)?;
            raw = self.open_sealed_bytes(path, &key, &raw)?;
        }
        String::from_utf8(raw).map_err(|_| StoreError::Utf8)
    }

    /// For multi-file changes that remove old records before saving new ones.
    /// Call after checking inputs. A fresh home may create its first key here.
    pub fn prepare_write_key(&self) -> Result<(), StoreError> {
        if self.encryption_enabled() {
            let key = self.key(true)?;
            crate::cipher(Some(&key)).map_err(|_| StoreError::Vault)?;
        }
        Ok(())
    }

    pub fn write_text(&self, path: &Path, text: &str) -> Result<(), StoreError> {
        let seal = self.seal_replacement(path) || path.ends_with(PROOF_ID_KEY);
        self.replace_text(path, text, seal)
    }

    /// [`Store::write_text`] that leaves the old file when `unchanged` says no.
    pub fn write_text_checked(
        &self,
        path: &Path,
        text: &str,
        unchanged: impl FnOnce() -> bool,
    ) -> Result<bool, StoreError> {
        let seal = self.seal_replacement(path) || path.ends_with(PROOF_ID_KEY);
        self.replace_text_if(path, text, seal, false, unchanged)
    }

    fn replace_text(&self, path: &Path, text: &str, seal: bool) -> Result<(), StoreError> {
        self.replace_text_if(path, text, seal, false, || true)
            .map(drop)
    }

    // Caller holds the sibling lock through publication.
    fn replace_rows(&self, path: &Path, text: &str, seal: bool) -> Result<(), StoreError> {
        self.replace_text_if(path, text, seal, true, || true)
            .map(drop)
    }

    fn switched_to_plain(&self, path: &Path) -> bool {
        self.encryption
            && self.root.join(crate::bulk::MARKER).exists()
            && !path.ends_with(PROOF_ID_KEY)
            && self.sealable(path)
    }

    /// `unchanged` runs once the new file is staged, just before the rename.
    fn replace_text_if(
        &self,
        path: &Path,
        text: &str,
        seal: bool,
        rows_locked: bool,
        unchanged: impl FnOnce() -> bool,
    ) -> Result<bool, StoreError> {
        let key = if seal { Some(self.key(true)?) } else { None };
        let bytes = atomic::encode(key.as_deref(), seal, text)?;
        crate::write_mark::mark();
        std::fs::create_dir_all(&self.root)?;
        let _ = std::fs::set_permissions(&self.root, std::fs::Permissions::from_mode(0o700));
        let token = TOKEN_FILES.iter().any(|name| path.ends_with(name));
        let mode = if token { 0o600 } else { 0o666 };
        let staged = atomic::stage_bytes(path, &bytes, mode, |_| Ok(()))?;
        if !unchanged() {
            return Ok(false);
        }
        let publish_plain = seal && self.switched_to_plain(path);
        let staged = if publish_plain {
            atomic::stage_bytes(path, text.as_bytes(), mode, |_| Ok(()))?
        } else {
            staged
        };
        std::fs::rename(&staged.0, path)?;
        // A new file can be absent from both scans if the marker lands
        // between the check and rename. Finish under the same writer lock.
        if rows_locked && seal && !publish_plain && self.switched_to_plain(path) {
            atomic::write_text(path, None, false, text)?;
        }
        trace_write(path)?;
        Ok(true)
    }

    /// Stage a text record and its YAML inputs before replacing either file.
    pub fn write_text_and_yaml(
        &self,
        record: (&Path, &str),
        inputs: (&Path, &Canon),
    ) -> Result<(), StoreError> {
        let yaml = json_yaml::yaml_write(inputs.1).map_err(|_| StoreError::Codec("yaml"))?;
        self.write_text_pair(record, (inputs.0, &yaml))
    }

    /// Stage two JSON records before replacing either saved file.
    pub fn write_json_pair(
        &self,
        first: (&Path, &Canon),
        second: (&Path, &Canon),
    ) -> Result<(), StoreError> {
        let first_json = json_yaml::json_write(first.1).map_err(|_| StoreError::Codec("json"))?;
        let second_json = json_yaml::json_write(second.1).map_err(|_| StoreError::Codec("json"))?;
        self.write_text_pair((first.0, &first_json), (second.0, &second_json))
    }

    /// Stage both text records under the caller's writer locks before publishing either.
    pub fn write_text_pair(
        &self,
        first: (&Path, &str),
        second: (&Path, &str),
    ) -> Result<(), StoreError> {
        let encode = |path: &Path, text: &str| {
            let seal = self.seal_replacement(path);
            let key = if seal { Some(self.key(true)?) } else { None };
            atomic::encode(key.as_deref(), seal, text)
        };
        let first_bytes = encode(first.0, first.1)?;
        let second_bytes = encode(second.0, second.1)?;
        crate::write_mark::mark();
        atomic::write_pair((first.0, &first_bytes), (second.0, &second_bytes))?;
        trace_write(first.0)?;
        trace_write(second.0)
    }

    pub fn write_text_if_changed(&self, path: &Path, text: &str) -> Result<bool, StoreError> {
        match self.read_text(path, None, true) {
            Ok(Some(old)) if old == text => return Ok(false),
            Ok(_) => {}
            Err(StoreError::Vault) => {}
            Err(error) => return Err(error),
        }
        self.write_text(path, text)?;
        Ok(true)
    }

    pub fn read_json(
        &self,
        path: &Path,
        default: Canon,
        create_key: bool,
    ) -> Result<Canon, StoreError> {
        match self.read_text(path, None, create_key)? {
            None => Ok(default),
            Some(text) => json_yaml::json_read(&text).map_err(|_| StoreError::Codec("json")),
        }
    }

    pub fn write_json(&self, path: &Path, value: &Canon) -> Result<(), StoreError> {
        self.write_text(
            path,
            &json_yaml::json_write(value).map_err(|_| StoreError::Codec("json"))?,
        )
    }

    pub fn write_json_if_changed(&self, path: &Path, value: &Canon) -> Result<bool, StoreError> {
        self.write_text_if_changed(
            path,
            &json_yaml::json_write(value).map_err(|_| StoreError::Codec("json"))?,
        )
    }

    pub fn read_yaml(
        &self,
        path: &Path,
        default: Canon,
        create_key: bool,
    ) -> Result<Canon, StoreError> {
        match self.read_text(path, None, create_key)? {
            None => Ok(default),
            Some(text) => {
                if let Some(value) = crate::settings::view(path, &text) {
                    return Ok(value);
                }
                let value = json_yaml::yaml_read(&text).map_err(|_| StoreError::Codec("yaml"))?;
                if value == Canon::Null {
                    Ok(default)
                } else {
                    Ok(value)
                }
            }
        }
    }

    pub fn write_yaml(&self, path: &Path, value: &Canon) -> Result<(), StoreError> {
        self.write_text(
            path,
            &json_yaml::yaml_write(value).map_err(|_| StoreError::Codec("yaml"))?,
        )
    }

    pub fn read_jsonl(&self, path: &Path, create_key: bool) -> Result<Vec<Canon>, StoreError> {
        let text = self
            .read_text(path, Some(""), create_key)?
            .unwrap_or_default();
        jsonl_rows(&text)
    }

    pub fn write_jsonl(&self, path: &Path, rows: &[Canon]) -> Result<(), StoreError> {
        self.write_text(path, &jsonl_text(rows)?)
    }

    pub fn append_jsonl(&self, path: &Path, rows: &[Canon]) -> Result<usize, StoreError> {
        self.append_jsonl_inner(path, rows, false)
    }

    /// Append only if the saved evidence is a complete JSONL file. Check while
    /// holding the same lock as the append.
    pub fn append_checked_jsonl(&self, path: &Path, rows: &[Canon]) -> Result<usize, StoreError> {
        self.append_jsonl_inner(path, rows, true)
    }

    fn append_jsonl_inner(
        &self,
        path: &Path,
        rows: &[Canon],
        checked: bool,
    ) -> Result<usize, StoreError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let new = jsonl_text(rows)?;
        lock::with_lock(path, || -> Result<(), StoreError> {
            let seal = if checked {
                self.encryption_enabled() && self.sealable(path)
            } else {
                self.sealed_rows(path)?
            };
            let old = if checked {
                match Self::read_regular_bytes(path) {
                    Ok(raw) => {
                        let raw = if raw.starts_with(crate::MAGIC) {
                            if !seal {
                                return Err(StoreError::Codec("sealed JSONL"));
                            }
                            self.open_sealed_bytes(path, &self.key(false)?, &raw)?
                        } else {
                            raw
                        };
                        let text = String::from_utf8(raw).map_err(|_| StoreError::Utf8)?;
                        if (!text.is_empty() && !text.ends_with('\n'))
                            || splitlines(&text).iter().any(|line| {
                                !strip(line).is_empty()
                                    && !matches!(json_yaml::json_read(line), Ok(Canon::Map(_)))
                            })
                        {
                            return Err(StoreError::Codec("incomplete JSONL"));
                        }
                        text
                    }
                    Err(StoreError::Io(e)) if e.kind() == ErrorKind::NotFound => String::new(),
                    Err(e) => return Err(e),
                }
            } else if seal {
                self.read_text(path, Some(""), true)?.unwrap_or_default()
            } else {
                String::new()
            };
            if !seal {
                let mut options = OpenOptions::new();
                options.append(true).create(true);
                if checked {
                    options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
                }
                crate::write_mark::mark();
                let mut file = options.open(path)?;
                file.write_all(new.as_bytes())?;
                return Ok(());
            }
            self.replace_rows(path, &(old + &new), true)
        })??;
        Ok(rows.len())
    }

    pub fn upsert_jsonl(
        &self,
        path: &Path,
        rows: &[Canon],
        fields: &[&str],
    ) -> Result<(usize, usize), StoreError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        lock::with_lock(path, || -> Result<(usize, usize), StoreError> {
            let seal = self.sealed_rows(path)?;
            let old = self.read_jsonl(path, true)?;
            let mut replaced = std::collections::HashSet::new();
            let mut out = index_rows(old, row_id, |id| {
                replaced.insert(id.clone());
            })?;
            let batch = index_rows(rows.iter().cloned(), row_id, |_| {})?;
            let mut added = Vec::new();
            for (id, row) in &batch {
                if let Some(slot) = out.get_mut(id) {
                    if fields.iter().any(|field| {
                        // Python dict.get: a missing field and an explicit
                        // JSON null both produce None.
                        !python_eq(
                            map_get(slot, field).unwrap_or(&Canon::Null),
                            map_get(row, field).unwrap_or(&Canon::Null),
                        )
                    }) {
                        *slot = row.clone();
                        replaced.insert(id.clone());
                    }
                } else {
                    added.push(row.clone());
                }
            }
            if !replaced.is_empty() || (!added.is_empty() && seal) {
                let all: Vec<Canon> = out.into_values().chain(added.iter().cloned()).collect();
                self.replace_rows(
                    path,
                    &jsonl_text(&all)?,
                    seal || self.seal_replacement(path),
                )?;
            } else if !added.is_empty() {
                crate::write_mark::mark();
                let mut file = OpenOptions::new().append(true).create(true).open(path)?;
                file.write_all(jsonl_text(&added)?.as_bytes())?;
            }
            Ok((added.len(), replaced.len()))
        })?
    }
}

/// Keep the first position and last value of each id in a JSONL stream.
pub fn index_rows<T, K: Eq + std::hash::Hash, E>(
    rows: impl IntoIterator<Item = T>,
    mut key: impl FnMut(&T) -> Result<K, E>,
    mut duplicate: impl FnMut(&K),
) -> Result<indexmap::IndexMap<K, T>, E> {
    use indexmap::map::Entry;
    let mut index = indexmap::IndexMap::new();
    for row in rows {
        match index.entry(key(&row)?) {
            Entry::Occupied(mut held) => {
                duplicate(held.key());
                held.insert(row);
            }
            Entry::Vacant(slot) => {
                slot.insert(row);
            }
        }
    }
    Ok(index)
}

fn row_id(row: &Canon) -> Result<String, StoreError> {
    match map_get(row, "id") {
        Some(Canon::Str(id)) => Ok(id.clone()),
        _ => Err(StoreError::Codec("jsonl-id")),
    }
}

fn map_get<'a>(row: &'a Canon, key: &str) -> Option<&'a Canon> {
    match row {
        Canon::Map(items) => items
            .iter()
            .find(|(name, _)| matches!(name, Canon::Str(text) if text == key))
            .map(|(_, value)| value),
        _ => None,
    }
}

/// Python's `==` on stored values: `1 == 1.0 == True`, and a dict ignores the
/// order of its keys.
fn python_eq(a: &Canon, b: &Canon) -> bool {
    let whole = |value: &Canon| match value {
        Canon::Bool(v) => Some(u8::from(*v).to_string()),
        Canon::Int(v) => Some(v.to_string()),
        _ => None,
    };
    match (a, b) {
        (Canon::Float(float), other) | (other, Canon::Float(float)) if whole(other).is_some() => {
            let text = if *float == 0.0 {
                "0".to_owned()
            } else {
                format!("{float:.0}")
            };
            float.fract() == 0.0 && whole(other) == Some(text)
        }
        (Canon::List(a), Canon::List(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| python_eq(a, b))
        }
        (Canon::Map(a), Canon::Map(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, value)| b.iter().any(|(k, v)| k == key && python_eq(value, v)))
        }
        _ => match (whole(a), whole(b)) {
            (Some(a), Some(b)) => a == b,
            _ => a == b,
        },
    }
}

/// Parse a complete JSONL file or a suffix starting at a line boundary.
pub fn jsonl_rows(text: &str) -> Result<Vec<Canon>, StoreError> {
    splitlines(text)
        .into_iter()
        .filter(|line| !strip(line).is_empty())
        .map(|line| json_yaml::json_read(line).map_err(|_| StoreError::Codec("jsonl")))
        .collect()
}

fn jsonl_text(rows: &[Canon]) -> Result<String, StoreError> {
    let mut out = String::new();
    for row in rows {
        out.push_str(&json_line(row).map_err(|_| StoreError::Codec("jsonl"))?);
    }
    Ok(out)
}

pub(crate) const TERMS_FILE: &str = "sensitive-terms.txt";

/// Python's `vault._canonical`: a URL-safe base64 text with its padding at
/// the end only, as Fernet writes a token.
fn canonical(token: &[u8]) -> bool {
    let pads = token.iter().rev().take_while(|&&b| b == b'=').count();
    token.len().is_multiple_of(4)
        && pads <= 2
        && token[..token.len() - pads]
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Python's `vault._terms_bytes` for the terms file: plain text appended after
/// the sealed part counts, so a name added with `>>` is never dropped.
fn open_terms(key: &str, raw: &[u8]) -> Result<Vec<u8>, StoreError> {
    let body = &raw[crate::MAGIC.len()..];
    let whole = || crate::open(Some(key), raw).map_err(|_| StoreError::Vault);
    if canonical(body) {
        return whole().or_else(|error| appended(key, body).ok_or(error));
    }
    appended(key, body).map_or_else(whole, Ok)
}

/// Python's `vault._appended`: the sealed text and the bytes after it. A
/// Fernet token holds 57 + 16k bytes, so only those lengths are tried,
/// longest first; the token's MAC proves which one is the sealed part.
fn appended(key: &str, body: &[u8]) -> Option<Vec<u8>> {
    let mut lengths = Vec::new();
    for k in 0usize.. {
        let n = 4 * (57 + 16 * k).div_ceil(3);
        if n >= body.len() {
            break;
        }
        lengths.push(n);
    }
    for &n in lengths.iter().rev() {
        let head = &body[..n];
        if !canonical(head) {
            continue;
        }
        let mut sealed = crate::MAGIC.to_vec();
        sealed.extend_from_slice(head);
        let Ok(mut text) = crate::open(Some(key), &sealed) else {
            continue;
        };
        let tail = &body[n..];
        if !(text.is_empty()
            || text.ends_with(b"\n")
            || tail.starts_with(b"\n")
            || tail.starts_with(b"\r"))
        {
            text.push(b'\n');
        }
        text.extend_from_slice(tail);
        return Some(text);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canon::Canon;
    use num_bigint::BigInt;

    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

    fn scratch(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "cb-store-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn row(id: &str, value: i64) -> Canon {
        Canon::Map(vec![
            (Canon::Str("id".into()), Canon::Str(id.into())),
            (Canon::Str("v".into()), Canon::Int(BigInt::from(value))),
        ])
    }

    #[test]
    fn bulk_rereads_each_record_under_its_writer_lock() {
        use crate::bulk::{self, RewritePoint};
        use std::time::Duration;
        for (rel, guard) in [
            ("work/feed/events.jsonl", "work/feed/.lock"),
            (
                "work/feed/originals.jsonl",
                "work/feed/.originals.jsonl.lock",
            ),
            ("work/agents/events.jsonl", "work/agents/.lock"),
            ("work/agents/events.jsonl", "work/agents/.events.jsonl.lock"),
            ("day/inbox.json", "day/inbox.lock"),
            ("work/team.yaml", "work/.team.lock"),
            ("work/evidence.jsonl", "work/.evidence.jsonl.lock"),
        ] {
            for decrypt in [true, false] {
                let dir = tempfile::tempdir().unwrap();
                let root = dir.path();
                let keys = |_: bool| Ok(KEY.to_owned());
                let path = root.join(rel);
                let writer = Store::new(root, decrypt, &keys);
                let held = lock::hold_exact(&root.join(guard)).unwrap();
                let (old, updated) = if rel == "day/inbox.json" {
                    (r#"{"status":"open"}"#, r#"{"status":"accepted"}"#)
                } else {
                    ("{\"v\":1}\n", "{\"v\":1}\n{\"v\":2}\n")
                };
                writer.write_text(&path, old).unwrap();
                let (tx, rx) = std::sync::mpsc::sync_channel(0);
                std::thread::scope(|scope| {
                    let job = scope.spawn(|| {
                        let store = Store::new(root, true, &keys);
                        let inspect = |file: &Path, point| {
                            if point == RewritePoint::Lock {
                                tx.send(()).unwrap();
                            }
                            if point == RewritePoint::Rename {
                                assert!(lock::try_with_exact_lock(&root.join(guard), || ())
                                    .unwrap()
                                    .is_none());
                                assert_eq!(file, path);
                            }
                            Ok(())
                        };
                        if decrypt {
                            bulk::decrypt_with(&store, inspect)
                        } else {
                            bulk::encrypt_all_with_targets(
                                &store,
                                std::slice::from_ref(&path),
                                inspect,
                            )
                        }
                    });
                    rx.recv_timeout(Duration::from_secs(5)).unwrap();
                    writer.write_text(&path, updated).unwrap();
                    drop(held);
                    assert_eq!(job.join().unwrap().unwrap(), 1);
                });
                assert_eq!(
                    writer.read_text(&path, None, false).unwrap().as_deref(),
                    Some(updated),
                    "{rel}"
                );
                assert_eq!(
                    std::fs::read(path).unwrap().starts_with(crate::MAGIC),
                    !decrypt
                );
            }
        }
    }

    #[test]
    fn folder_rewrites_preserve_fifty_concurrent_appends() {
        use std::sync::mpsc;
        use std::time::Duration;
        for folder in ["work/feed", "work/agents"] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let path = root.join(folder).join("events.jsonl");
            let keys = |_: bool| Ok(KEY.to_owned());
            let store = Store::new(root, true, &keys);
            store.write_jsonl(&path, &[row("old", 0)]).unwrap();
            let primary = root.join(folder).join(".lock");
            assert_eq!(
                lock::writer_locks(&path),
                [primary.clone(), lock::lock_path(&path)]
            );
            let held = lock::hold_exact(&primary).unwrap();
            let mut expected = store.read_jsonl(&path, false).unwrap();
            expected.push(row("rewritten", 1));
            let (tx, rx) = mpsc::channel();
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    let writer = Store::new(root, true, &keys);
                    tx.send(()).unwrap();
                    for i in 0..50 {
                        writer.append_jsonl(&path, &[row("append", i)]).unwrap();
                    }
                    tx.send(()).unwrap();
                });
                rx.recv_timeout(Duration::from_secs(5)).unwrap();
                assert_eq!(
                    rx.recv_timeout(Duration::from_millis(100)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                );
                store.write_jsonl(&path, &expected).unwrap();
                drop(held);
                rx.recv_timeout(Duration::from_secs(10)).unwrap();
            });
            expected.extend((0..50).map(|i| row("append", i)));
            assert_eq!(
                store.read_jsonl(&path, false).unwrap(),
                expected,
                "{folder}"
            );
            lock::with_exact_lock(&primary, || {
                lock::with_lock(&path, || {
                    assert!(lock::try_with_exact_lock(&lock::lock_path(&path), || ())
                        .unwrap()
                        .is_none());
                })
                .unwrap();
            })
            .unwrap();
        }
    }

    #[test]
    fn mode_lock_alias_and_plain_files_do_not_get_extra_locks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let keys = |_: bool| Ok(KEY.to_owned());
        let store = Store::new(root, true, &keys);
        let mode = root.join(".encryption.lock");
        let record = root.join("Encryption");
        let alias = lock::lock_path(&record);
        std::fs::write(&mode, "").unwrap();
        if !alias.exists() {
            std::fs::hard_link(&mode, &alias).unwrap();
        }
        store.write_text(&record, "synthetic").unwrap();
        let plain = root.join("plain.txt");
        std::fs::write(&plain, "plain").unwrap();
        assert_eq!(crate::bulk::decrypt_all(&store).unwrap(), 1);
        assert_eq!(std::fs::read_to_string(&record).unwrap(), "synthetic");
        assert!(!lock::lock_path(&plain).exists());
        assert_eq!(crate::bulk::encrypt_all(&store).unwrap(), 2);
        assert_eq!(std::fs::metadata(mode).unwrap().len(), 0);
    }

    #[test]
    fn a_new_append_paused_at_key_lookup_rechecks_the_mode() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("watch.jsonl");
        let keys = |_: bool| Ok(KEY.to_owned());
        let decrypt = Store::new(root, true, &keys);
        // The writer holds its lock and chose encryption. Neither scan can
        // see this new file until the writer publishes its first rows.
        let paused = |_: bool| {
            assert_eq!(
                lock::try_with_exact_lock(&lock::lock_path(&path), || ()).unwrap(),
                None
            );
            assert_eq!(crate::bulk::decrypt_all(&decrypt).unwrap(), 0);
            Ok(KEY.to_owned())
        };
        let rows = [row("a", 1), row("b", 2)];
        Store::new(root, true, &paused)
            .append_jsonl(&path, &rows)
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            jsonl_text(&rows).unwrap()
        );
    }

    #[test]
    fn late_decrypt_holds_the_append_lock_until_rename() {
        use crate::bulk::{decrypt_with, RewritePoint};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let keys = |_: bool| Ok(KEY.to_owned());
        let store = Store::new(root, true, &keys);
        let first = root.join("profile.yaml");
        let late = root.join("watch.jsonl");
        store.write_text(&first, "synthetic").unwrap();
        let check_read = |_: bool| {
            if !store.encryption_enabled() {
                assert_eq!(
                    lock::try_with_exact_lock(&lock::lock_path(&late), || ()).unwrap(),
                    None
                );
            }
            Ok(KEY.to_owned())
        };
        let reader = Store::new(root, true, &check_read);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let mut writer = None;
            let count = decrypt_with(&reader, |path, point| {
                if point != RewritePoint::Rename {
                    return Ok(());
                }
                if path == first {
                    store.append_jsonl(&late, &[row("a", 1)])?;
                } else if path == late {
                    assert!(!store.encryption_enabled());
                    let file = late.clone();
                    let started = tx.clone();
                    writer = Some(scope.spawn(move || {
                        let busy = lock::try_with_exact_lock(&lock::lock_path(&file), || ())
                            .unwrap()
                            .is_none();
                        started.send(busy).unwrap();
                        Store::new(root, true, &keys)
                            .append_jsonl(&file, &[row("b", 2)])
                            .unwrap();
                    }));
                    assert!(rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap());
                }
                Ok(())
            })
            .unwrap();
            assert_eq!(count, 2);
            writer.unwrap().join().unwrap();
        });
        assert_eq!(
            std::fs::read_to_string(late).unwrap(),
            jsonl_text(&[row("a", 1), row("b", 2)]).unwrap()
        );
    }

    #[test]
    fn retry_after_the_marker_opens_the_remaining_rows() {
        use crate::bulk::{decrypt_all, decrypt_with, BulkError, RewritePoint};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let keys = |_: bool| Ok(KEY.to_owned());
        let store = Store::new(root, true, &keys);
        let first = root.join("profile.yaml");
        let late = root.join("watch.jsonl");
        store.write_text(&first, "synthetic").unwrap();
        let rows = [row("a", 1), row("b", 2)];
        let stopped = decrypt_with(&store, |path, point| {
            if point == RewritePoint::Rename {
                if path == first {
                    store.append_jsonl(&late, &rows)?;
                } else if path == late {
                    return Err(BulkError::Io);
                }
            }
            Ok(())
        });
        assert!(matches!(stopped, Err(BulkError::Io)));
        assert!(!store.encryption_enabled());
        assert!(std::fs::read(&late).unwrap().starts_with(crate::MAGIC));
        assert_eq!(decrypt_all(&store).unwrap(), 1);
        assert_eq!(
            std::fs::read_to_string(late).unwrap(),
            jsonl_text(&rows).unwrap()
        );
        assert_eq!(std::fs::read_to_string(first).unwrap(), "synthetic");
    }

    #[test]
    fn decrypt_also_opens_a_terminal_log_saved_after_the_scan() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let keys = |_: bool| Ok(KEY.to_owned());
        let writer = Store::new(root, true, &keys);
        writer
            .write_text(&root.join("profile.yaml"), "synthetic")
            .unwrap();
        let log = root.join("day/log-2026-11-30.md");
        // A terminal writer can still save after enumeration.
        let during_rewrite = |_: bool| {
            if !log.exists() {
                writer.write_text(&log, "today").unwrap();
            }
            Ok(KEY.to_owned())
        };
        let reader = Store::new(root, true, &during_rewrite);
        assert_eq!(crate::bulk::decrypt_all(&reader).unwrap(), 2);
        assert_eq!(std::fs::read(&log).unwrap(), b"today");
        assert_eq!(crate::bulk::status(&reader).unwrap().sealed, 0);
        let lock = root.join(".encryption.lock");
        assert_eq!(crate::bulk::encrypt_all(&writer).unwrap(), 2);
        assert_eq!(crate::bulk::status(&writer).unwrap().files, 2);
        assert_eq!(std::fs::metadata(&lock).unwrap().len(), 0);
        assert_eq!(crate::bulk::decrypt_all(&writer).unwrap(), 2);
        assert_eq!(std::fs::metadata(lock).unwrap().len(), 0);
    }

    #[test]
    fn evidence_history_indexes_each_row_once_and_idle_bytes_stay_put() {
        for n in [14_600, 29_200] {
            let root = scratch("history");
            let keys = |_: bool| Ok(KEY.to_owned());
            let store = Store::new(&root, false, &keys);
            let path = root.join("rows.jsonl");
            let rows = (0..n).map(|i| row(&i.to_string(), i)).collect::<Vec<_>>();
            store.write_jsonl(&path, &rows).unwrap();
            let before = std::fs::read(&path).unwrap();
            let mut steps = 0;
            let indexed = index_rows(
                rows,
                |r| {
                    steps += 1;
                    row_id(r)
                },
                |_| panic!("unexpected duplicate"),
            )
            .unwrap();
            assert_eq!(steps, n);
            assert!(indexed
                .into_values()
                .eq((0..n).map(|i| row(&i.to_string(), i))));
            assert_eq!(store.upsert_jsonl(&path, &[], &["v"]).unwrap(), (0, 0));
            assert_eq!(std::fs::read(&path).unwrap(), before);
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn upsert_is_one_transaction_with_python_order_and_counts() {
        let root = scratch("upsert");
        let keys = |_: bool| Ok(KEY.to_owned());
        let store = Store::new(&root, true, &keys);
        let path = root.join("rows.jsonl");
        store
            .write_jsonl(&path, &[row("a", 1), row("a", 2)])
            .unwrap();
        assert_eq!(
            store
                .upsert_jsonl(&path, &[row("a", 2), row("b", 3), row("b", 4)], &["v"])
                .unwrap(),
            (1, 1)
        );
        assert_eq!(
            store.read_jsonl(&path, true).unwrap(),
            vec![row("a", 2), row("b", 4)]
        );
        let before = std::fs::read(&path).unwrap();
        assert_eq!(
            store.upsert_jsonl(&path, &[row("a", 2)], &["v"]).unwrap(),
            (0, 0)
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn upsert_missing_and_null_are_python_noops_but_a_real_change_rewrites() {
        use std::os::unix::fs::MetadataExt;
        let root = scratch("missing-null");
        let keys = |_: bool| Ok(KEY.to_owned());
        let store = Store::new(&root, true, &keys);
        let path = root.join("rows.jsonl");
        let missing = Canon::Map(vec![(Canon::Str("id".into()), Canon::Str("a".into()))]);
        let explicit_null = Canon::Map(vec![
            (Canon::Str("id".into()), Canon::Str("a".into())),
            (Canon::Str("v".into()), Canon::Null),
        ]);
        store.write_jsonl(&path, &[missing]).unwrap();
        let before = std::fs::read(&path).unwrap();
        let metadata = std::fs::metadata(&path).unwrap();
        let identity = (metadata.ino(), metadata.mtime(), metadata.mtime_nsec());
        assert_eq!(
            store.upsert_jsonl(&path, &[explicit_null], &["v"]).unwrap(),
            (0, 0)
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let metadata = std::fs::metadata(&path).unwrap();
        assert_eq!(
            (metadata.ino(), metadata.mtime(), metadata.mtime_nsec()),
            identity
        );
        assert_eq!(
            store.upsert_jsonl(&path, &[row("a", 1)], &["v"]).unwrap(),
            (0, 1)
        );
        assert_eq!(store.read_jsonl(&path, true).unwrap(), vec![row("a", 1)]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn invalid_utf8_is_not_a_rewrite_permission() {
        let root = scratch("utf8");
        std::fs::create_dir_all(root.join("logs")).unwrap();
        let path = root.join("logs/bad.txt");
        std::fs::write(&path, [0xff]).unwrap();
        let keys = |_: bool| Ok(KEY.to_owned());
        let store = Store::new(&root, true, &keys);
        assert!(matches!(
            store.write_text_if_changed(&path, "new"),
            Err(StoreError::Utf8)
        ));
        assert_eq!(std::fs::read(&path).unwrap(), [0xff]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn missing_reads_are_lazy_and_nofollow_refuses_a_symlink() {
        let root = scratch("reads");
        std::fs::create_dir_all(&root).unwrap();
        let calls = std::cell::Cell::new(0);
        let keys = |_: bool| {
            calls.set(calls.get() + 1);
            Ok(KEY.to_owned())
        };
        let store = Store::new(&root, true, &keys);
        assert_eq!(
            store
                .read_json(&root.join("missing.json"), int_for_test(7), true)
                .unwrap(),
            int_for_test(7)
        );
        assert_eq!(calls.get(), 0);
        let target = root.join("target.txt");
        std::fs::write(&target, "synthetic").unwrap();
        let link = root.join("link.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(store.read_text_nofollow(&link, true).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"synthetic");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn replay_checkout_and_sealed_missing_key_keep_their_rules() {
        let root = scratch("replay");
        let path = root.join("learn/project/replay/1/note.txt");
        std::fs::create_dir_all(path.parent().unwrap().join(".git")).unwrap();
        std::fs::write(
            path.parent().unwrap().join(".git/HEAD"),
            "ref: refs/heads/synthetic\n",
        )
        .unwrap();
        let keys = |_: bool| Ok(KEY.to_owned());
        let store = Store::new(&root, true, &keys);
        store.write_text(&path, "plain").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"plain");

        // Near misses stay sealable: not a PR number, no checkout, not a
        // replay folder, not under `learn/`.
        for near in [
            "learn/project/replay/not-a-pr/note.txt",
            "learn/project/replay/7/note.txt",
            "learn/project/other/1/note.txt",
            "work/project/replay/1/note.txt",
        ] {
            let near = root.join(near);
            store.write_text(&near, "synthetic record").unwrap();
            assert!(store.sealable(&near), "{near:?}");
            assert!(std::fs::read(&near).unwrap().starts_with(crate::MAGIC));
        }

        let sealed = root.join("sealed.txt");
        store.write_text(&sealed, "secret").unwrap();
        let no_keys = |_: bool| Err(StoreError::NoKey);
        let unreadable = Store::new(&root, true, &no_keys);
        assert!(matches!(
            unreadable.read_text(&sealed, None, false),
            Err(StoreError::NoKey)
        ));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rewrites_keep_sealed_rows_even_in_a_plain_folder() {
        let root = scratch("linked-rows");
        std::fs::create_dir_all(root.join("out")).unwrap();
        let keys = |_: bool| Ok(KEY.to_owned());
        let store = Store::new(&root, true, &keys);
        let original = root.join("rows.jsonl");
        store
            .write_jsonl(&original, &[row("a", 1), row("b", 2)])
            .unwrap();
        let before = std::fs::read(&original).unwrap();
        for append in [true, false] {
            let path = root.join(format!("out/{append}.jsonl"));
            std::os::unix::fs::symlink(&original, &path).unwrap();
            let mut expected = vec![row("a", 1), row("b", 2)];
            if append {
                store.append_jsonl(&path, &[row("c", 3)]).unwrap();
                expected.push(row("c", 3));
            } else {
                store.upsert_jsonl(&path, &[row("b", 4)], &["v"]).unwrap();
                expected[1] = row("b", 4);
            }
            assert!(!path.is_symlink());
            assert!(std::fs::read(&path).unwrap().starts_with(crate::MAGIC));
            assert_eq!(store.read_jsonl(&path, false).unwrap(), expected);
            store.append_jsonl(&path, &[row("d", 5)]).unwrap();
            expected.push(row("d", 5));
            store.upsert_jsonl(&path, &[row("a", 6)], &["v"]).unwrap();
            expected[0] = row("a", 6);
            assert!(std::fs::read(&path).unwrap().starts_with(crate::MAGIC));
            assert_eq!(store.read_jsonl(&path, false).unwrap(), expected);
            assert_eq!(std::fs::read(&original).unwrap(), before);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn write_only_metrics_allow_plaintext_append_only_with_encryption_off() {
        let root = scratch("write-only");
        let out = root.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let path = out.join("metrics.jsonl");
        let keys = |_: bool| Ok(KEY.to_owned());
        let plain = Store::new(&root, false, &keys);
        let encrypted = Store::new(&root, true, &keys);
        plain.write_jsonl(&path, &[row("a", 1)]).unwrap();
        let mode =
            |bits| std::fs::set_permissions(&path, std::fs::Permissions::from_mode(bits)).unwrap();
        mode(0o200);
        // Privileged runners may still have read access.
        if std::fs::File::open(&path).is_err_and(|e| e.kind() == ErrorKind::PermissionDenied) {
            assert!(matches!(encrypted.append_jsonl(&path,&[row("denied",3)]),
                Err(StoreError::Io(e)) if e.kind()==ErrorKind::PermissionDenied));
        }
        assert_eq!(plain.append_jsonl(&path, &[row("b", 2)]).unwrap(), 1);
        mode(0o600);
        assert_eq!(
            plain.read_jsonl(&path, false).unwrap(),
            vec![row("a", 1), row("b", 2)]
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_missing_key_leaves_the_draft_link_and_root_mode_untouched() {
        let root = scratch("draft-key");
        std::fs::create_dir_all(root.join("out")).unwrap();
        let keys = |_: bool| Ok(KEY.to_owned());
        Store::new(&root, true, &keys)
            .write_text(&root.join("sealed.md"), "saved")
            .unwrap();
        let note = root.join("draft.md");
        let target = root.join("out/plain.md");
        std::fs::write(&target, "before").unwrap();
        std::os::unix::fs::symlink(&target, &note).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o750)).unwrap();
        let missing = |_: bool| Err(StoreError::NoKey);
        crate::write_mark::reset();
        assert!(matches!(
            Store::new(&root, true, &missing).write_text(&note, "after"),
            Err(StoreError::NoKey)
        ));
        assert!(!crate::write_mark::started());
        assert_eq!(
            std::fs::metadata(&root).unwrap().permissions().mode() & 0o777,
            0o750
        );
        assert_eq!(std::fs::read_link(note).unwrap(), target);
        assert_eq!(std::fs::read_to_string(target).unwrap(), "before");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn replacing_a_note_link_seals_the_new_entry() {
        let base = scratch("note-link");
        let root = base.join("data");
        std::fs::create_dir_all(root.join("notes")).unwrap();
        let keys = |_: bool| Ok(KEY.to_owned());
        let store = Store::new(&root, true, &keys);
        let outside = base.join("missing.md");
        let alias = base.join("alias");
        std::os::unix::fs::symlink(root.join("notes"), &alias).unwrap();
        let note = alias.join("link.md");
        for paired in [false, true] {
            std::os::unix::fs::symlink(&outside, &note).unwrap();
            if paired {
                store
                    .write_text_pair((&root.join("other.md"), "other"), (&note, "sample"))
                    .unwrap();
                let companion = root.join("other.md");
                assert!(std::fs::read(&companion).unwrap().starts_with(crate::MAGIC));
                assert_eq!(
                    store.read_text_nofollow(&companion, false).unwrap(),
                    "other"
                );
            } else {
                store.write_text(&note, "sample").unwrap();
            }
            assert!(!outside.exists());
            assert!(!note.is_symlink());
            assert!(std::fs::read(&note).unwrap().starts_with(crate::MAGIC));
            assert_eq!(store.read_text_nofollow(&note, false).unwrap(), "sample");
            std::fs::remove_file(&note).unwrap();
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_missing_file_behind_a_link_or_dots_is_sealable() {
        let base = scratch("missing");
        let root = base.join("data");
        std::fs::create_dir_all(root.join("notes")).unwrap();
        std::fs::create_dir_all(base.join("out")).unwrap();
        let link = |from: &str, to: &Path| std::os::unix::fs::symlink(to, base.join(from)).unwrap();
        link("out/linked", &root.join("notes"));
        link("out/dangling.md", &root.join("notes/b.md"));
        link("out/away.md", &base.join("elsewhere.md"));
        let keys = |_: bool| Ok(KEY.to_owned());
        let store = Store::new(&root, true, &keys);
        for inside in [
            "out/linked/a.md",
            "out/dangling.md",
            "out/../data/notes/c.md",
            "data/none/../notes/d.md",
        ] {
            assert!(store.sealable(&base.join(inside)), "{inside}");
        }
        for outside in ["out/away.md", "out/e.md", "data/../out/f.md"] {
            assert!(!store.sealable(&base.join(outside)), "{outside}");
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    /// A root that is not there yet goes through the same function as the
    /// path: a link or `..` in it must not send a new file out as plain text.
    #[test]
    fn a_new_data_root_behind_a_link_or_dots_is_sealed() {
        let base = scratch("new-root");
        std::fs::create_dir_all(base.join("real")).unwrap();
        std::os::unix::fs::symlink(base.join("real"), base.join("alias")).unwrap();
        let keys = |_: bool| Ok(KEY.to_owned());
        for root in ["alias/data", "none/../data"] {
            let root = base.join(root);
            let store = Store::new(&root, true, &keys);
            assert!(store.sealable(&root.join("notes/a.md")), "{root:?}");
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_path_through_a_loop_of_links_is_never_plain() {
        let base = scratch("loop");
        let root = base.join("data");
        std::fs::create_dir_all(&root).unwrap();
        std::os::unix::fs::symlink(&root, base.join("alias")).unwrap();
        std::os::unix::fs::symlink("b.md", root.join("a.md")).unwrap();
        std::os::unix::fs::symlink("a.md", root.join("b.md")).unwrap();
        let keys = |_: bool| Ok(KEY.to_owned());
        let store = Store::new(&root, true, &keys);
        assert!(store.sealable(&base.join("alias/a.md")));
        std::fs::remove_dir_all(base).unwrap();
    }

    /// macOS only: the disk there ignores letter case, and `canonicalize`
    /// answers in the case on the disk.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_data_root_typed_in_another_letter_case_is_sealed() {
        let base = scratch("case");
        std::fs::create_dir_all(base.join("data/notes")).unwrap();
        let root = base.join("DATA");
        let keys = |_: bool| Ok(KEY.to_owned());
        let store = Store::new(&root, true, &keys);
        let disk = base.join("data").canonicalize().unwrap();
        for path in [
            root.join("notes/new.md"),
            base.join("data/notes/new.md"),
            disk.join("notes/new.md"),
        ] {
            assert!(store.sealable(&path), "{path:?}");
            store.write_text(&path, "secret").unwrap();
            assert!(std::fs::read(&path).unwrap().starts_with(crate::MAGIC));
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn career_ops_files_stay_plaintext() {
        let root = scratch("career-ops");
        let path = root.join("career-ops/reports/001-synthetic.md");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let keys = |_: bool| Ok(KEY.to_owned());
        let store = Store::new(&root, true, &keys);
        assert!(!store.sealable(&path));
        store.write_text(&path, "plain").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"plain");
        assert!(store.sealable(&root.join("career-ops-notes.md")));
        std::fs::remove_dir_all(root).unwrap();
    }

    fn int_for_test(value: i64) -> Canon {
        Canon::Int(BigInt::from(value))
    }

    #[test]
    fn an_appended_term_in_the_sealed_terms_file_counts_as_python_reads_it() {
        // Issue #786: `init` seals the terms file and the CLI says to add names
        // to it. A padded token ("") and an unpadded one (41 bytes) both keep
        // the appended line; any other sealed file reads as before.
        for (n, seed) in ["", "# names that must never leave careerbrew\n"]
            .iter()
            .enumerate()
        {
            let root = scratch(&format!("terms-{n}"));
            std::fs::create_dir_all(&root).unwrap();
            let keys = |_: bool| Ok(KEY.to_owned());
            let store = Store::new(&root, true, &keys);
            let path = root.join("sensitive-terms.txt");
            store.write_text(&path, seed).unwrap();
            let raw = std::fs::read(&path).unwrap();
            assert_eq!(raw.ends_with(b"="), seed.is_empty());
            let mut appended = raw.clone();
            appended.extend_from_slice(b"Zorblax\n");
            std::fs::write(&path, &appended).unwrap();
            let text = store.read_text(&path, None, true).unwrap().unwrap();
            assert_eq!(text, format!("{seed}Zorblax\n"));
            assert_eq!(store.read_text_nofollow(&path, true).unwrap(), text);
            let other = root.join("notes.txt");
            store.write_text(&other, "").unwrap();
            let mut tail = std::fs::read(&other).unwrap();
            tail.extend_from_slice(b"tail\n");
            std::fs::write(&other, tail).unwrap();
            assert_eq!(store.read_text(&other, None, true).unwrap().unwrap(), "");
            std::fs::remove_dir_all(root).unwrap();
        }
    }
}

#[cfg(test)]
mod python_eq_tests {
    use super::*;

    #[test]
    fn values_compare_as_in_python() {
        let map = |a: &str, b: &str| {
            let key = |k: &str| (Canon::Str(k.into()), Canon::Null);
            Canon::Map(vec![key(a), key(b)])
        };
        let one = Canon::Int(1.into());
        assert!(python_eq(&one, &Canon::Float(1.0)));
        assert!(python_eq(&Canon::Bool(true), &one));
        assert!(python_eq(&Canon::Float(-0.0), &Canon::Int(0.into())));
        assert!(python_eq(&map("a", "b"), &map("b", "a")));
        assert!(!python_eq(&one, &Canon::Float(1.5)));
        assert!(!python_eq(&one, &Canon::Str("1".into())));
    }
}

#[cfg(test)]
mod resolve_tests {
    use super::resolve;

    /// A saved source identity holds the resolved inbox, present or not.
    #[test]
    fn links_and_missing_parts_resolve_as_python_does() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(base.join("real/deep")).unwrap();
        std::os::unix::fs::symlink("real/deep", base.join("link")).unwrap();
        std::os::unix::fs::symlink("loop", base.join("loop")).unwrap();
        assert_eq!(
            resolve(&base.join("link/missing.json")),
            Some(base.join("real/deep/missing.json"))
        );
        // A later `..` leaves the link's target.
        assert_eq!(resolve(&base.join("link/../x")), Some(base.join("real/x")));
        assert_eq!(resolve(&base.join("loop")), None);
        // A missing relative inbox is absolute, as in Python (#2091).
        assert_eq!(
            resolve(std::path::Path::new("no-such-folder/inbox.json")),
            Some(
                std::env::current_dir()
                    .unwrap()
                    .join("no-such-folder/inbox.json")
            )
        );
    }
}
