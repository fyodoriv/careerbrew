//! #673. A proof id and a snapshot name are keyed with a random key, so they
//! say nothing about the address. A plain hash let anyone test likely ones.
//! The caller holds the records lock while it moves or writes.
use careerbrew_vault::store::Store;
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use std::io::Read;
use std::path::{Path, PathBuf};

const KEY_FILE: &str = "work/proofs/id.key";
const SNAPSHOTS: &str = "work/proofs/snapshots";

pub(super) struct Key {
    bytes: Vec<u8>,
    /// Not on disk yet: `keep` writes it before the first keyed name.
    new: bool,
}

/// The id of a proof before #673.
pub(super) fn plain_id(key: &str) -> String {
    format!("p{}", &careerbrew_sessions::digest(key)[..10])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn is_hex(text: &str) -> bool {
    text.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

/// `p` and 16 hex digits. A plain id has 10.
fn keyed_id(id: &str) -> bool {
    id.strip_prefix('p')
        .is_some_and(|rest| rest.len() == 16 && is_hex(rest))
}

fn plain_snapshot(name: &str) -> bool {
    name.len() == 64 && is_hex(name)
}

impl Key {
    #[cfg(test)]
    pub(super) fn test() -> Self {
        Key {
            bytes: vec![7; 32],
            new: false,
        }
    }

    fn mac(&self, kind: &str, text: &str) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.bytes).expect("any key length");
        mac.update(kind.as_bytes());
        mac.update(text.as_bytes());
        hex(&mac.finalize().into_bytes())
    }

    pub(super) fn id(&self, key: &str) -> String {
        format!("p{}", &self.mac("id:", key)[..16])
    }

    /// The new name of a snapshot, from its plain one. Any other name stays.
    pub(super) fn snapshot(&self, name: &str) -> String {
        if plain_snapshot(name) {
            format!("k{}", self.mac("snapshot:", name))
        } else {
            name.to_owned()
        }
    }

    /// Writes a new key, sealed and with mode 0600.
    pub(super) fn keep(&self, store: &Store, root: &Path) -> Result<(), &'static str> {
        if !self.new {
            return Ok(());
        }
        let path = root.join(KEY_FILE);
        if !super::record_state::usable(root, &path) {
            return Err("cannot write work/proofs/id.key");
        }
        store
            .write_text(&path, &format!("{}\n", hex(&self.bytes)))
            .map_err(|_| "cannot write work/proofs/id.key")
    }
}

/// The names of the snapshot files that still are a plain hash of their text,
/// and whether any file has a keyed name.
fn snapshot_names(root: &Path) -> Result<(Vec<String>, bool), &'static str> {
    let failed = "cannot list work/proofs/snapshots; check the folder permissions and try again";
    let entries = match std::fs::read_dir(root.join(SNAPSHOTS)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), false)),
        Err(_) => return Err(failed),
    };
    let mut plain = Vec::new();
    let mut keyed = false;
    for entry in entries {
        let name = entry.map_err(|_| failed)?.file_name();
        let Some(stem) = name.to_str().and_then(|name| name.strip_suffix(".txt")) else {
            continue;
        };
        if plain_snapshot(stem) {
            plain.push(stem.to_owned());
        }
        keyed |= stem.strip_prefix('k').is_some_and(plain_snapshot);
    }
    Ok((plain, keyed))
}

/// The key of this store. A new one is made only while nothing is keyed: a
/// lost key is never replaced in silence.
pub(super) fn open(store: &Store, root: &Path, rows: &[Value]) -> Result<Key, &'static str> {
    let keyed: Vec<&Value> = rows
        .iter()
        .filter(|row| row["id"].as_str().is_some_and(keyed_id))
        .collect();
    let unreadable =
        "cannot read work/proofs/id.key; restore that file from a backup, then run this again";
    let saved = store
        .read_text(&root.join(KEY_FILE), None, false)
        .map_err(|_| unreadable)?;
    let Some(saved) = saved else {
        if !keyed.is_empty() || snapshot_names(root)?.1 {
            return Err("the proof id key work/proofs/id.key is missing; restore that file from a backup, then run this again");
        }
        let mut bytes = vec![0; 32];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut source| source.read_exact(&mut bytes))
            .map_err(|_| "cannot read random bytes for a new proof id key")?;
        return Ok(Key { bytes, new: true });
    };
    let text = saved.trim();
    if text.len() != 64 || !is_hex(text) {
        return Err(unreadable);
    }
    let bytes = (0..32)
        .map(|at| u8::from_str_radix(&text[2 * at..2 * at + 2], 16))
        .collect::<Result<_, _>>()
        .map_err(|_| unreadable)?;
    let key = Key { bytes, new: false };
    let matches = |row: &&Value| {
        row["key"]
            .as_str()
            .is_some_and(|text| row["id"] == key.id(text))
    };
    if !keyed.is_empty() && !keyed.iter().any(matches) {
        return Err("work/proofs/id.key does not match the saved proofs; restore the right file from a backup, then run this again");
    }
    Ok(key)
}

/// The sources of a record and of its history, where a snapshot is named.
fn snapshot_fields(row: &mut Value) -> Vec<&mut Value> {
    let Some(fields) = row.as_object_mut() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (name, value) in fields.iter_mut() {
        let Some(list) = value.as_array_mut() else {
            continue;
        };
        for item in list {
            let holder = match name.as_str() {
                "sources" => Some(item),
                "history" => item.get_mut("old"),
                _ => None,
            };
            if let Some(snapshot) = holder.and_then(|holder| holder.get_mut("snapshot")) {
                found.push(snapshot);
            }
        }
    }
    found
}

fn has_plain_id(row: &Value) -> bool {
    row["key"]
        .as_str()
        .is_some_and(|key| row["id"] == plain_id(key))
}

/// Whether the store holds a name from before #673.
pub(super) fn needs_move(root: &Path, rows: &[Value]) -> bool {
    rows.iter().any(|row| {
        has_plain_id(row)
            || snapshot_fields(&mut row.clone())
                .iter()
                .any(|name| name.as_str().is_some_and(plain_snapshot))
    }) || snapshot_names(root).is_ok_and(|(plain, _)| !plain.is_empty())
}

/// Gives saved rows their keyed names. A moved record keeps its old id in
/// `old_id`, so a note that holds it still finds the proof. Returns whether a
/// row changed. `move_snapshots` renames the files before the rows are written.
pub(super) fn migrate(rows: &mut [Value], key: &Key) -> bool {
    let mut changed = false;
    for row in rows {
        if has_plain_id(row) {
            let id = key.id(row["key"].as_str().unwrap_or_default());
            row["old_id"] = row["id"].take();
            row["id"] = json!(id);
            changed = true;
        }
        for snapshot in snapshot_fields(row) {
            if let Some(name) = snapshot.as_str().filter(|name| plain_snapshot(name)) {
                *snapshot = json!(key.snapshot(name));
                changed = true;
            }
        }
    }
    changed
}

/// Writes a new key, then renames the snapshot files. Each new name follows
/// from the old one, so a run that stops half way is finished by the next one.
pub(super) fn move_snapshots(store: &Store, root: &Path, key: &Key) -> Result<(), &'static str> {
    let (plain, _) = snapshot_names(root)?;
    key.keep(store, root)?;
    let failed = "cannot rename a proof snapshot";
    let folder: PathBuf = root.join(SNAPSHOTS);
    for name in plain {
        let from = folder.join(format!("{name}.txt"));
        let to = folder.join(format!("{}.txt", key.snapshot(&name)));
        if !super::record_state::usable(root, &from) || !super::record_state::usable(root, &to) {
            return Err(failed);
        }
        std::fs::rename(from, to).map_err(|_| failed)?;
    }
    Ok(())
}
