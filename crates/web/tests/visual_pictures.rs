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
    let empty = compare(root, &["failures"], true);
    assert!(String::from_utf8_lossy(&empty.stdout).contains("no visual test failed"));
    put(root, "web/test-results/test/sample-actual.png", PNG);
    put(
        root,
        "web/test-results/test/sample-diff.png",
        &[PNG, &[0]].concat(),
    );
    put(
        root,
        "web/test-results/test/error-context.md",
        b"- heading \"Next step\"",
    );
    put(root, "web/test-results/test/trace.zip", b"never print this");
    let out = compare(root, &["failures"], true);
    use sha2::{Digest, Sha256};
    let printed = String::from_utf8(out.stdout).unwrap();
    assert!(!printed.contains("never print") && !printed.contains("trace.zip"));
    assert!(printed.contains("printed 3 file(s)"));
    assert!(printed.contains("- heading \"Next step\""));
    assert!(printed.contains(&format!(
        "visual-failure-begin web/test-results/test/sample-actual.png {:x}",
        Sha256::digest(PNG)
    )));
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

fn check_rows(root: &Path, pictures: &[(&str, &[u8])]) {
    use sha2::{Digest, Sha256};
    let rows = root.join(ROWS);
    assert_eq!(
        fs::read_to_string(rows.join("web/z.png.tsv")).unwrap(),
        "synthetic\tabc\t-\n"
    );
    let folder = rows.join(Path::new(PIC).parent().unwrap());
    assert_eq!(fs::read_dir(folder).unwrap().count(), pictures.len());
    for (name, bytes) in pictures {
        let digest = Sha256::digest(bytes);
        assert_eq!(
            fs::read_to_string(rows.join(format!("{name}.tsv"))).unwrap(),
            format!("generated\t{digest:x}\tweb/visual/us-01-example.spec.ts\n")
        );
        assert_eq!(fs::read(root.join(name)).unwrap(), *bytes);
    }
}

#[test]
fn two_picture_fetch_and_row_refresh_preserve_unrelated_entries() {
    const OTHER: &str = "web/visual/__screenshots__/us-01-example.spec.ts/sample-desktop-linux.png";
    // Enough bytes for a truncated second picture to include two full log lines.
    let phone = [PNG, &[9; 4096]].concat();
    let desktop = [phone.as_slice(), &[0]].concat();
    let runner = tempfile::tempdir().unwrap();
    put(runner.path(), OTHER, &desktop);
    put(runner.path(), PIC, &phone);
    let output = compare(runner.path(), &["print", OTHER, PIC], true);
    let lines = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|s| format!("draw (ubuntu-24.04)\tDraw\t2026-11-14T10:00:00Z {s}\n"))
        .collect::<Vec<_>>();
    let start = lines
        .iter()
        .position(|s| s.contains(&format!("visual-picture-begin {PIC}")))
        .unwrap();
    for native in [true, false] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let row = format!("{ROWS}/{PIC}.tsv");
        put(root, &row, b"stale");
        put(
            root,
            &format!("{ROWS}/web/z.png.tsv"),
            b"synthetic\tabc\t-\n",
        );
        put(root, "run.log", lines[..start + 3].concat().as_bytes());
        let fetch = || invoke(root, native, &["fetch", "--log", "run.log"]);
        let cut = fetch();
        assert_eq!(cut.status.code(), Some(1), "{cut:?}");
        // The native parser catches the missing end marker before decoding.
        // The shell reports the checksum of the truncated bytes.
        let diagnostic = if native {
            "incomplete picture block"
        } else {
            "does not have the SHA-256 the run printed"
        };
        assert!(
            String::from_utf8_lossy(&cut.stderr).contains(diagnostic),
            "{cut:?}"
        );
        let mut corrupted = lines.clone();
        corrupted[start + 1] = corrupted[start + 1].replace("iVBOR", "xVBOR");
        put(root, "run.log", corrupted.concat().as_bytes());
        let bad = fetch();
        assert_eq!(bad.status.code(), Some(1), "{bad:?}");
        assert!(
            String::from_utf8_lossy(&bad.stderr)
                .contains("does not have the SHA-256 the run printed"),
            "{bad:?}"
        );
        assert!(!root.join("web").exists());
        assert_eq!(fs::read(root.join(&row)).unwrap(), b"stale");
        assert_eq!(
            fs::read_to_string(root.join(format!("{ROWS}/web/z.png.tsv"))).unwrap(),
            "synthetic\tabc\t-\n"
        );
        assert!(!root.join(format!("{ROWS}/{OTHER}.tsv")).exists());
        put(root, "run.log", lines.concat().as_bytes());
        let done = fetch();
        assert!(done.status.success(), "{done:?}");
        assert!(String::from_utf8_lossy(&done.stdout).contains("wrote 2 picture(s)"));
        check_rows(root, &[(PIC, &phone), (OTHER, &desktop)]);
        fs::remove_file(root.join(OTHER)).unwrap();
        put(root, &row, b"stale");
        let refreshed = invoke(root, native, &["rows"]);
        assert!(refreshed.status.success(), "{refreshed:?}");
        let summary = String::from_utf8(refreshed.stdout).unwrap();
        assert!(summary.contains("wrote 1 row(s)") && summary.contains("removed 1 row(s)"));
        check_rows(root, &[(PIC, &phone)]);
    }
}

#[test]
fn untrusted_paths_and_empty_logs_are_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let valid = log();
    for path in [
        "web/visual/__screenshots__/../../../scripts/check.sh",
        "/tmp/next-step-phone-linux.png",
        &PIC.replace("-linux", "-darwin"),
        &PIC.replace("-linux", "-windows"),
        &PIC.replace("/sample-", "/../x.spec.ts/sample-"),
        ".github/workflows/ci.yml",
    ] {
        put(root, "run.log", valid.replace(PIC, path).as_bytes());
        let out = compare(root, &["fetch", "--log", "run.log"], false);
        assert_eq!(out.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&out.stderr).contains("refused path in the log"));
        assert!(!root.join("web").exists() && !root.join(".github").exists());
    }
    put(
        root,
        "run.log",
        b"draw\tstep\t2026-11-14T10:00:00Z nothing printed\n",
    );
    let empty = compare(root, &["fetch", "--log", "run.log"], false);
    assert_eq!(empty.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&empty.stderr).contains("the log holds no picture"));
}

#[test]
fn only_a_local_drawing_run_can_reach_log_download() {
    for (origin, allowed) in [
        (".github/workflows/ci.yml pull_request false", false),
        (".github/workflows/ci.yml pull_request true", false),
        (
            ".github/workflows/visual-pictures.yml workflow_dispatch false",
            false,
        ),
        (
            ".github/workflows/visual-pictures.yml workflow_dispatch true",
            true,
        ),
    ] {
        for native in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path();
            put(root,"gh",format!("#!/bin/sh\nif [ \"$1\" = api ]; then echo '{origin}'; exit 0; fi\ntouch log-read\nexit 1\n").as_bytes());
            fs::set_permissions(root.join("gh"), fs::Permissions::from_mode(0o755)).unwrap();
            let out = invoke(root, native, &["fetch", "123"]);
            assert!(!out.status.success());
            assert_eq!(root.join("log-read").exists(), allowed);
            let error = if allowed {
                "cannot read the log of run 123"
            } else {
                "not a drawing run of this repository"
            };
            assert!(
                String::from_utf8_lossy(&out.stderr).contains(error),
                "{out:?}"
            );
        }
    }
}

#[test]
fn draw_rejects_shell_syntax_and_directs_other_platforms_to_linux() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("web")).unwrap();
    put(root, "node", b"#!/bin/sh\necho darwin\n");
    fs::set_permissions(root.join("node"), fs::Permissions::from_mode(0o755)).unwrap();
    for pattern in ["US-117; rm -rf .", "$(id)", "a`b`"] {
        let rejected = compare(root, &["draw", "changed", pattern], false);
        assert_eq!(rejected.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&rejected.stderr)
            .contains("the test name pattern may hold only"));
    }
    let out = compare(root, &["draw"], false);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("draw runs on the hosted Linux runner only: gh workflow run visual-pictures.yml --ref <branch>"));
    assert!(!err.contains("visual:update"));
}
