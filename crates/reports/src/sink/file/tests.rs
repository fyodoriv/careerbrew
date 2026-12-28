use super::*;
use std::path::PathBuf;

const LINE: &str = "{\"careerbrew\":1,\"event\":\"cli.run\",\"time\":1}\n";

/// A link-free folder: a macOS temporary folder sits behind a link.
fn folder() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    (dir, root)
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn a_new_file_and_its_folders_are_private() {
    let (_dir, root) = folder();
    let path = root.join("a/b/counts.jsonl");
    append(&path, LINE, MAX_BYTES).unwrap();
    append(&path, LINE, MAX_BYTES).unwrap();
    assert_eq!(read(&path), LINE.repeat(2));
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&path), 0o600);
    assert_eq!(mode(&root.join("a")), 0o700);
}

#[test]
fn a_link_anywhere_on_the_way_writes_nothing() {
    let (_dir, root) = folder();
    let outside = root.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::create_dir(root.join("inside")).unwrap();
    let link = root.join("inside/link");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    for path in [link.join("counts.jsonl"), link.join("new/counts.jsonl")] {
        assert_eq!(append(&path, LINE, MAX_BYTES), Err(LINKED));
    }
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);

    // The file itself: a symbolic link, then a second name of another file.
    let other = outside.join("other.jsonl");
    std::fs::write(&other, LINE).unwrap();
    let path = root.join("inside/counts.jsonl");
    std::os::unix::fs::symlink(&other, &path).unwrap();
    assert_eq!(append(&path, LINE, MAX_BYTES), Err(UNSAFE));
    std::fs::remove_file(&path).unwrap();
    std::fs::hard_link(&other, &path).unwrap();
    assert_eq!(append(&path, LINE, MAX_BYTES), Err(UNSAFE));
    assert_eq!(read(&other), LINE);
}

#[test]
fn another_file_is_left_as_it_is() {
    let (_dir, root) = folder();
    let path = root.join("notes.jsonl");
    for text in ["{\"kept\": true}\nno newline", "x"] {
        std::fs::write(&path, text).unwrap();
        assert_eq!(append(&path, LINE, MAX_BYTES), Err(NOT_OURS));
        assert_eq!(read(&path), text);
    }
}

#[test]
fn rotation_keeps_every_file() {
    let (_dir, root) = folder();
    let path = root.join("counts.jsonl");
    let rotated = root.join("counts.jsonl.1");
    let max = LINE.len() as u64;
    append(&path, LINE, max).unwrap();
    append(&path, LINE, max).unwrap();
    assert_eq!(read(&path), LINE);
    assert_eq!(read(&rotated), LINE);

    // A rotation target that exists stops the write and changes nothing.
    std::fs::write(&rotated, "kept\n").unwrap();
    assert_eq!(append(&path, LINE, max), Err(ROTATED));
    assert_eq!(read(&path), LINE);
    assert_eq!(read(&rotated), "kept\n");

    // A link as the target is a target that exists, wherever it points.
    std::fs::remove_file(&rotated).unwrap();
    std::os::unix::fs::symlink(root.join("nowhere"), &rotated).unwrap();
    assert_eq!(append(&path, LINE, max), Err(ROTATED));
    assert_eq!(read(&path), LINE);
    assert!(!root.join("nowhere").exists());
}

#[test]
fn a_short_write_at_every_byte_leaves_whole_lines() {
    let (_dir, root) = folder();
    let path = root.join("counts.jsonl");
    for cut in 0..LINE.len() {
        std::fs::write(&path, LINE).unwrap();
        let short = append_through(&path, LINE.as_bytes(), MAX_BYTES, |file, bytes| {
            file.write_all(&bytes[..cut])?;
            Err(io::ErrorKind::WriteZero.into())
        });
        assert_eq!(short, Err(FAILED), "{cut}");
        assert_eq!(read(&path), LINE, "{cut}");
    }
}

/// A killed process runs no cleanup: the next append repairs the tail.
#[test]
fn an_interruption_at_every_byte_is_repaired_by_the_next_append() {
    let (_dir, root) = folder();
    let path = root.join("counts.jsonl");
    for whole in [0, 1] {
        for cut in 0..LINE.len() {
            let before = LINE.repeat(whole);
            std::fs::write(&path, format!("{before}{}", &LINE[..cut])).unwrap();
            append(&path, LINE, MAX_BYTES).unwrap();
            assert_eq!(read(&path), format!("{before}{LINE}"), "{whole} {cut}");
        }
    }
}

#[test]
fn a_held_folder_refuses_the_second_writer() {
    let (_dir, root) = folder();
    let path = root.join("counts.jsonl");
    let (held, _) = open_folder(&path).unwrap();
    flock(&held, FlockOperation::NonBlockingLockExclusive).unwrap();
    assert_eq!(append(&path, LINE, MAX_BYTES), Err(BUSY));
    assert!(!path.exists());
}

#[test]
fn a_record_holds_the_allowlisted_object_and_its_time() {
    let event = serde_json::json!({
        "event": "cli.run",
        "distinct_id": "i",
        "timestamp": "1970-01-01T00:01:00Z",
        "properties": {"command": "start", "$geoip_disable": true},
    });
    let line = body(&[event], "install");
    assert!(
        line.as_bytes().starts_with(MARK) && line.ends_with("}\n"),
        "{line}"
    );
    let record: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(
        record,
        serde_json::json!({
            "careerbrew": 1, "command": "start", "event": "cli.run",
            "install_id": "install", "time": 60,
        })
    );
}
