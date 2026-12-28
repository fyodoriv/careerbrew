//! The saved-draft receipts that only the native program writes (#58):
//! `drafts/waiting/<24 hex>.json`. The recording predates them.

use super::run::digest;
use serde_json::Value;
use std::fs::Metadata;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

fn draft_id(name: &str, extension: &str) -> bool {
    name.strip_suffix(extension).is_some_and(|id| {
        id.len() == 24 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// A sealed record, or `{"target", "saved"}` under the digest of its target.
fn receipt_content(name: &str, bytes: &[u8]) -> bool {
    if bytes.starts_with(b"CBV1\n") {
        return true;
    }
    let Ok(Value::Object(fields)) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    let text = |key: &str| fields.get(key).and_then(Value::as_str);
    fields.len() == 2
        && text("saved").is_some_and(|at| careerbrew_vault::clock::aware_at(at).is_some())
        && text("target")
            .is_some_and(|target| name == format!("{}.json", &digest(target.as_bytes())[..24]))
}

/// Whether the entry at `relative` is one of `folders`, or a receipt in one.
/// A receipt stands only beside the saved text of the same draft.
pub(super) fn native_receipt(
    folders: &[&str],
    root: &Path,
    relative: &str,
    metadata: &Metadata,
) -> bool {
    let mode = metadata.permissions().mode() & 0o777;
    if folders.contains(&relative) {
        return metadata.is_dir() && mode == 0o755;
    }
    let Some((folder, name)) = relative.rsplit_once('/') else {
        return false;
    };
    let Some(drafts) = folder.strip_suffix("/waiting") else {
        return false;
    };
    folders.contains(&folder)
        && draft_id(name, ".json")
        && metadata.is_file()
        && mode == 0o644
        && root
            .join(drafts)
            .join(name.replace(".json", ".txt"))
            .is_file()
        && std::fs::read(root.join(relative)).is_ok_and(|bytes| receipt_content(name, &bytes))
}

/// The write log without the receipt writes. Each one follows the write of its
/// own draft; any other one, a second one too, stays and is compared.
pub(super) fn without_receipt_writes(folders: &[&str], operations: Vec<String>) -> Vec<String> {
    let receipt = |at: usize| {
        let Some((folder, name)) = operations[at]
            .strip_prefix("<owned>/")
            .and_then(|path| path.rsplit_once('/'))
        else {
            return false;
        };
        if !folders.contains(&folder) || !draft_id(name, ".json") || at == 0 {
            return false;
        }
        let drafts = folder.trim_end_matches("/waiting");
        operations[at - 1] == format!("<owned>/{drafts}/{}", name.replace(".json", ".txt"))
    };
    (0..operations.len())
        .filter(|at| !receipt(*at))
        .map(|at| operations[at].clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const FOLDERS: &[&str] = &["w/data/drafts/waiting"];

    #[test]
    fn only_a_receipt_of_a_saved_draft_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let id = &digest(b"a target")[..24];
        let other = "0".repeat(24);
        let waiting = root.join("w/data/drafts/waiting");
        fs::create_dir_all(&waiting).unwrap();
        fs::set_permissions(&waiting, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(root.join(format!("w/data/drafts/{id}.txt")), "text").unwrap();
        let accepted = |relative: &str, content: &str| {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            native_receipt(FOLDERS, root, relative, &path.metadata().unwrap())
        };
        let good = r#"{"target":"a target","saved":"2026-10-19T09:00:00+00:00"}"#;
        let receipt = format!("w/data/drafts/waiting/{id}.json");
        assert!(accepted(&receipt, good));
        assert!(accepted(&receipt, "CBV1\nsealed"));
        assert!(native_receipt(
            FOLDERS,
            root,
            "w/data/drafts/waiting",
            &waiting.metadata().unwrap()
        ));
        for wrong in [
            "plain text",
            r#"{"target":"another","saved":"2026-10-19T09:00:00+00:00"}"#,
            r#"{"target":"a target","saved":"today"}"#,
            r#"{"target":"a target","saved":"2026-10-19T09:00:00+00:00","text":"reply"}"#,
        ] {
            assert!(!accepted(&receipt, wrong), "{wrong}");
        }
        for path in [
            format!("w/data/drafts/waiting/{other}.json"),
            format!("w/data/drafts/waiting/{id}.txt"),
            format!("w/data/drafts/waiting/deeper/{id}.json"),
            "w/data/drafts/waiting/extra.json".to_owned(),
            format!("x/data/drafts/waiting/{id}.json"),
            format!("w/data/drafts/{id}.json"),
        ] {
            assert!(!accepted(&path, "CBV1\nsealed"), "{path}");
        }
    }

    #[test]
    fn only_the_receipt_write_after_its_draft_leaves_the_log() {
        let id = "a".repeat(24);
        let draft = format!("<owned>/w/data/drafts/{id}.txt");
        let receipt = format!("<owned>/w/data/drafts/waiting/{id}.json");
        let kept = |log: &[&String]| {
            without_receipt_writes(FOLDERS, log.iter().map(|line| (*line).clone()).collect())
        };
        assert_eq!(kept(&[&draft, &receipt]), std::slice::from_ref(&draft));
        assert_eq!(
            kept(&[&draft, &receipt, &receipt]),
            [&draft, &receipt].map(Clone::clone)
        );
        assert_eq!(kept(&[&receipt]), std::slice::from_ref(&receipt));
        let elsewhere = receipt.replace("/w/", "/x/");
        assert_eq!(
            kept(&[&draft, &elsewhere]),
            [&draft, &elsewhere].map(Clone::clone)
        );
    }
}
