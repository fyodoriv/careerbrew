use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::Path,
    process::{Command, Output},
};

const PIC: &str = "web/visual/__screenshots__/us-01-example.spec.ts/sample-phone-linux.png";
const ROWS: &str = "docs/proof/public-readiness-binaries.d";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nsynthetic";

fn invoke(root: &Path, native: bool, args: &[&str]) -> Output {
    let mut c = if native {
        Command::new(env!("CARGO_BIN_EXE_visual-pictures"))
    } else {
        let mut c = Command::new("/bin/bash");
        c.arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/visual-pictures.sh"));
        c
    };
    c.current_dir(root)
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", root.display()))
        .env("HOME", root)
        .env("VISUAL_PICTURES_ROOT", root)
        .args(args)
        .output()
        .unwrap()
}
fn compare(root: &Path, args: &[&str], ok: bool) -> Output {
    let old = invoke(root, false, args);
    assert_eq!(old.status.success(), ok, "{old:?}");
    assert_eq!(invoke(root, true, args), old);
    old
}
fn put(root: &Path, name: &str, bytes: &[u8]) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn log() -> String {
    let temp = tempfile::tempdir().unwrap();
    put(temp.path(), PIC, PNG);
    let output = compare(temp.path(), &["print", PIC], true);
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|s| format!("job\tstep\ttime {s}\r\n"))
        .collect()
}

#[test]
fn transport_rows_and_removal() {
    let log = log();
    let verify = |native| {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let row = root.join(format!("{ROWS}/{PIC}.tsv"));
        fs::create_dir_all(root.join(ROWS)).unwrap();
        put(root, "run.log", log.as_bytes());
        let fetched = invoke(root, native, &["fetch", "--log", "run.log"]);
        assert!(fetched.status.success(), "{fetched:?}");
        assert_eq!(fs::read(root.join(PIC)).unwrap(), PNG);
        let content = fs::read(&row).unwrap();
        fs::write(&row, "stale").unwrap();
        let written = invoke(root, native, &["rows"]);
        assert_eq!(fs::read(&row).unwrap(), content);
        fs::remove_file(root.join(PIC)).unwrap();
        let removed = invoke(root, native, &["rows"]);
        assert!(!row.exists());
        (fetched, content, written, removed)
    };
    assert_eq!(verify(true), verify(false));
}

#[test]
fn invalid_log_never_writes_an_earlier_picture() {
    let log = log();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for bad in [
        log.replace(PIC, "../outside.png"),
        log.replace("iVBOR", "xVBOR"),
        log.replace(PIC, "web/visual/invalid.png"),
    ] {
        put(root, "run.log", format!("{log}{bad}").as_bytes());
        compare(root, &["fetch", "--log", "run.log"], false);
        assert!(!root.join(PIC).exists());
    }
    put(root, "run.log", log.as_bytes());
    let other = tempfile::tempdir().unwrap();
    put(other.path(), "run.log", log.as_bytes());
    put(other.path(), PIC, b"existing");
    fs::hard_link(other.path().join(PIC), other.path().join("linked")).unwrap();
    assert!(!invoke(other.path(), true, &["fetch", "--log", "run.log"])
        .status
        .success());
    assert_eq!(fs::read(other.path().join("linked")).unwrap(), b"existing");
    let outside = tempfile::tempdir().unwrap();
    symlink(outside.path(), root.join("web")).unwrap();
    assert!(!invoke(root, true, &["fetch", "--log", "run.log"])
        .status
        .success());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn failure_output_filters_traces_and_checks_workflow_origin() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    compare(root, &["failures"], true);
    put(root, "web/test-results/test/sample-actual.png", PNG);
    put(root, "web/test-results/test/error-context.md", b"synthetic");
    put(root, "web/test-results/test/trace.zip", b"never print this");
    let out = compare(root, &["failures"], true);
    assert!(!String::from_utf8(out.stdout)
        .unwrap()
        .contains("never print"));
    put(root, "run.log", log().as_bytes());
    for origin in ["false", "true"] {
        let body=format!("#!/bin/sh\nif [ \"$1\" = api ]; then echo '.github/workflows/visual-pictures.yml workflow_dispatch {origin}'; else cat run.log; fi\n");
        put(root, "gh", body.as_bytes());
        fs::set_permissions(root.join("gh"), fs::Permissions::from_mode(0o755)).unwrap();
        compare(root, &["fetch", "123"], origin == "true");
        assert_eq!(root.join(PIC).exists(), origin == "true");
    }
}

#[test]
fn draw_validates_patterns_and_requires_a_fresh_comparison() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("web")).unwrap();
    for (tool,body) in [("node","echo linux"),("fc-match","echo font"),("git","exit 0"),("npx","echo \"$@\"\ncase \"$*\" in *--version*) exit 0;; *--update-snapshots*) exit 0;; *) exit 1;; esac")]{
        put(root,tool,format!("#!/bin/sh\n{body}\n").as_bytes());
        fs::set_permissions(root.join(tool),fs::Permissions::from_mode(0o755)).unwrap();
    }
    compare(root, &["draw", "changed", "bad;pattern"], false);
    compare(root, &["draw", "changed", "Example one"], false);
    compare(root, &["draw", "none"], false);
}
