use super::*;
use std::path::PathBuf;

const LINE: &str = "{\"careerbrew\":1,\"event\":\"cli.run\",\"time\":1}\n";

/// A link-free folder: a macOS temporary folder sits behind a link.
fn folder() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    (dir, root)
}

fn line(time: u64) -> String {
    format!("{{\"careerbrew\":1,\"event\":\"cli.run\",\"time\":{time}}}\n")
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
    // The last three are shorter than our mark, or one byte short of it.
    let cut = &LINE[..MARK.len() - 1];
    for text in ["{\"kept\": true}\nno newline", "x", "{", "{\"", cut] {
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert_eq!(append(&path, LINE, MAX_BYTES), Err(NOT_OURS), "{text}");
        assert_eq!(read(&path), text);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640, "{text}");
    }
    // An empty file is ours to fill. It is not removed, so a program that holds
    // it open writes to the same file.
    std::fs::write(&path, "").unwrap();
    let held = std::fs::File::open(&path).unwrap();
    append(&path, LINE, 1).unwrap();
    assert_eq!(read(&path), LINE);
    let inode = std::fs::metadata(&path).unwrap().ino();
    assert_eq!(held.metadata().unwrap().ino(), inode);
}

#[test]
fn a_long_file_name_still_gets_its_lines() {
    let (_dir, root) = folder();
    let path = root.join(format!("{}.jsonl", "n".repeat(240)));
    append(&path, LINE, MAX_BYTES).unwrap();
    assert_eq!(read(&path), LINE);
}

#[test]
fn rotation_keeps_every_file() {
    let (_dir, root) = folder();
    let path = root.join("counts.jsonl");
    let rotated = root.join("counts.jsonl.1");
    let [first, second, third] = [1, 2, 3].map(line);
    let max = first.len() as u64;
    append(&path, &first, max).unwrap();
    append(&path, &second, max).unwrap();
    assert_eq!(read(&path), second);
    assert_eq!(read(&rotated), first);

    // A rotation target that exists stops the write and changes nothing.
    assert_eq!(append(&path, &third, max), Err(ROTATED));
    assert_eq!(read(&path), second);
    assert_eq!(read(&rotated), first);

    // A link as the target is a target that exists, wherever it points.
    std::fs::remove_file(&rotated).unwrap();
    std::os::unix::fs::symlink(root.join("nowhere"), &rotated).unwrap();
    assert_eq!(append(&path, &third, max), Err(ROTATED));
    assert_eq!(read(&path), second);
    assert!(!root.join("nowhere").exists());
}

#[test]
fn a_short_write_at_every_byte_leaves_whole_lines() {
    let (_dir, root) = folder();
    let path = root.join("counts.jsonl");
    let short = |cut: usize| {
        append_through(&path, LINE.as_bytes(), MAX_BYTES, move |file, bytes| {
            file.write_all(&bytes[..cut])?;
            Err(io::ErrorKind::WriteZero.into())
        })
    };
    for cut in 0..LINE.len() {
        // The first write of a file leaves nothing at all.
        assert_eq!(short(cut), Err(FAILED), "{cut}");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0, "{cut}");
    }
    std::fs::write(&path, LINE).unwrap();
    for cut in 0..LINE.len() {
        assert_eq!(short(cut), Err(FAILED), "{cut}");
        assert_eq!(read(&path), LINE, "{cut}");
    }
}

/// A killed process runs no cleanup: the next append repairs the tail.
#[test]
fn an_interruption_at_every_byte_is_repaired_by_the_next_append() {
    let (_dir, root) = folder();
    let path = root.join("counts.jsonl");
    for cut in 0..LINE.len() {
        std::fs::write(&path, format!("{LINE}{}", &LINE[..cut])).unwrap();
        append(&path, LINE, MAX_BYTES).unwrap();
        assert_eq!(read(&path), LINE.repeat(2), "{cut}");
    }
}

/// A process killed in the first write of a file leaves no file at its name,
/// so no short file ever has to be taken for ours.
#[test]
fn an_interrupted_first_write_leaves_the_name_free() {
    for cut in 0..LINE.len() {
        let (_dir, root) = folder();
        let path = root.join("counts.jsonl");
        // A panic unwinds past every cleanup in `append_through`.
        let killed = std::panic::catch_unwind(|| {
            append_through(&path, LINE.as_bytes(), MAX_BYTES, |file, bytes| {
                file.write_all(&bytes[..cut]).unwrap();
                panic!("killed");
            })
        });
        assert!(killed.is_err());
        assert!(!path.exists(), "{cut}");
        append(&path, LINE, MAX_BYTES).unwrap();
        assert_eq!(read(&path), LINE, "{cut}");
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

/// A child process keeps a copy of the lock from its fork to its exec.
#[test]
fn a_lock_held_for_a_moment_is_waited_for() {
    let (_dir, root) = folder();
    let path = root.join("counts.jsonl");
    let (held, _) = open_folder(&path).unwrap();
    flock(&held, FlockOperation::NonBlockingLockExclusive).unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(LOCK_PAUSE * 5);
        drop(held);
    });
    assert_eq!(append(&path, LINE, MAX_BYTES), Ok(()));
    release.join().unwrap();
    assert_eq!(read(&path), LINE);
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
