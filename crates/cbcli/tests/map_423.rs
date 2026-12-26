//! Where `metrics weekly` may write its export (#2088, issue 423). No Python
//! runs.
mod port_home;
use careerbrew_cli::steps::rust28e3::{export_parent, write_private_export};
use port_home::Home;
use serde_json::Value;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

const NOW: &str = "2026-11-06T12:00:00+00:00";
const NAME: &str = "weekly-2026-W45.json";
const SETTINGS: (&str, &str) = ("settings.yaml", "metrics_share: true\ntimezone: Etc/UTC\n");

fn weekly(home: &Home, dir: &Path) -> (i32, String, String) {
    let dir = dir.to_str().unwrap();
    home.run_with(
        NOW,
        &[("CAREERBREW_METRICS_DIR", dir)],
        &["metrics", "weekly"],
    )
}

#[test]
fn the_export_lands_in_an_outside_folder_and_in_the_plaintext_data_folders() {
    for place in ["external", "data/plugins", "data/out"] {
        let home = Home::new(&[SETTINGS]);
        let dir = home.base.join(place).join("metrics");
        let (code, out, err) = weekly(&home, &dir);
        assert_eq!(code, 0, "{place}: {out}{err}");
        let file = dir.join(NAME);
        let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{place}");
        let payload: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert!(payload["metrics"].is_object(), "{place}: {payload}");
    }
}

#[test]
fn the_export_is_refused_in_the_sealed_part_of_the_data_folder() {
    let home = Home::new(&[SETTINGS]);
    fs::create_dir_all(home.data.join("work")).unwrap();
    fs::create_dir_all(home.data.join("out")).unwrap();
    symlink(home.data.join("work"), home.data.join("out/to-work")).unwrap();
    for place in ["", "work/metrics", "out/to-work/metrics"] {
        let (code, out, err) = weekly(&home, &home.data.join(place));
        assert_eq!(code, 1, "{place}: {out}{err}");
        assert!(
            out.contains("outside the protected folders of the data folder"),
            "{place}: {out}"
        );
        assert!(!home.data.join(place).join(NAME).exists(), "{place}");
    }
    assert_eq!(fs::read_dir(home.data.join("work")).unwrap().count(), 0);
}

/// (data root, protected folder, outside folder) under one scratch folder.
fn places(base: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let root = base.join("records");
    let protected = root.join("work");
    let external = base.join("external");
    fs::create_dir_all(&protected).unwrap();
    fs::create_dir_all(&external).unwrap();
    (root, protected, external)
}

#[test]
fn a_folder_link_that_turns_to_protected_data_is_refused_at_write_time() {
    let scratch = tempfile::tempdir().unwrap();
    let (root, protected, external) = places(scratch.path());
    let link = scratch.path().join("metrics-link");
    symlink(&external, &link).unwrap();
    export_parent(&link, NAME, &root).unwrap();

    fs::remove_file(&link).unwrap();
    symlink(&protected, &link).unwrap();
    let error = export_parent(&link, NAME, &root).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    assert_eq!(fs::read_dir(&protected).unwrap().count(), 0);
}

#[test]
fn an_output_link_to_protected_data_that_appears_late_is_refused() {
    let scratch = tempfile::tempdir().unwrap();
    let (root, protected, external) = places(scratch.path());
    let original = protected.join("existing.json");
    fs::write(&original, "synthetic original").unwrap();
    let parent = export_parent(&external, NAME, &root).unwrap();

    symlink(&original, parent.join(NAME)).unwrap();
    let error = write_private_export(&parent, NAME, &root, "{}").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    assert_eq!(fs::read_to_string(&original).unwrap(), "synthetic original");
    assert!(parent.join(NAME).is_symlink());
}

/// The write itself fails: a child of this test program runs with a file size
/// limit of zero and ignores the signal, so the write returns an error.
#[test]
fn a_failed_write_keeps_the_old_file_and_leaves_no_temporary() {
    if let Some(base) = std::env::var_os("MAP423_FAILING_BASE") {
        let base = PathBuf::from(base);
        let parent = base.join("external");
        let payload = serde_json::json!({
            "machine_id": "synthetic",
            "metrics": {
                "day_plans": 1,
                "evidence_items": 2,
                "keep_share": 0.5,
                "promo_coverage": 0.25,
                "sessions": 3,
            },
            "tool": "careerbrew",
            "version": "0",
            "week": "2026-W45",
        });
        let error =
            write_private_export(&parent, NAME, &base.join("records"), &payload.to_string())
                .unwrap_err();
        // The temporary-file library adds the path, which drops the raw code.
        let cause = format!("os error {}", libc::EFBIG);
        assert!(error.to_string().contains(&cause), "{error}");
        return;
    }
    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path().canonicalize().unwrap();
    let (_, _, external) = places(&base);
    fs::write(external.join(NAME), "synthetic original").unwrap();

    let child = Command::new("/bin/sh")
        .args(["-c", "trap '' XFSZ; ulimit -f 0; exec \"$@\"", "sh"])
        .arg(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "a_failed_write_keeps_the_old_file_and_leaves_no_temporary",
        ])
        .env("MAP423_FAILING_BASE", &base)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&child.stdout);
    assert!(
        child.status.success() && out.contains("1 passed"),
        "{child:?}"
    );
    assert_eq!(
        fs::read_to_string(external.join(NAME)).unwrap(),
        "synthetic original"
    );
    assert_eq!(fs::read_dir(&external).unwrap().count(), 1);
}
