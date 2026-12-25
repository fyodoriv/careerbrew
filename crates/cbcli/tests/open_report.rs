//! `careerbrew open --report` with no built web app: the run page file opens
//! in the browser. A checkout with no `web/dist` stands in for that.
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

const ID: &str = "start-20261130-090000";

fn open(base: &Path, report: &str) -> Output {
    open_in(base, &base.join("data"), report)
}

fn open_in(base: &Path, data: &Path, report: &str) -> Output {
    let pages = data.join("out/reports");
    std::fs::create_dir_all(&pages).unwrap();
    std::fs::create_dir_all(base.join("repo")).unwrap();
    std::fs::write(data.join(".plaintext"), "").unwrap();
    let summary = format!(
        "{{\"id\": \"{ID}\", \"run\": \"start\", \"at\": \"2026-11-30T09:00:00+00:00\", \"seq\": 1}}"
    );
    std::fs::write(pages.join(format!("{ID}.json")), summary).unwrap();
    std::fs::write(pages.join(format!("{ID}.html")), "<p>page</p>").unwrap();
    let browser = base.join("browser");
    let seen = base.join("seen");
    std::fs::write(
        &browser,
        format!("#!/bin/sh\necho \"$1\" >> {}\n", seen.display()),
    )
    .unwrap();
    std::fs::set_permissions(&browser, std::fs::Permissions::from_mode(0o755)).unwrap();
    Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(["open", "--report", report])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", base)
        .env("BROWSER", &browser)
        .env("CAREERBREW_HOME", data)
        .env("CAREERBREW_KEY_FILE", base.join("backup.key"))
        .env("CAREERBREW_ENCRYPT", "off")
        .env("CAREERBREW_NATIVE_REPO", base.join("repo"))
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .env("DO_NOT_TRACK", "1")
        .output()
        .unwrap()
}

#[test]
fn a_page_opens_by_id_run_name_and_latest() {
    for report in [ID, "start", "latest"] {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let out = open(&base, report);
        assert_eq!(out.status.code(), Some(0), "{report}: {out:?}");
        let page = format!("{}/data/out/reports/{ID}.html", base.display());
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            format!("opened run page {ID} in your browser ({page})\n")
        );
        assert_eq!(
            std::fs::read_to_string(base.join("seen")).unwrap(),
            format!("file://{page}\n")
        );
    }
}

#[test]
fn an_unknown_page_opens_nothing() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let out = open(&base, "checkup");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "no run page checkup (see: careerbrew report list)\n"
    );
    assert!(!base.join("seen").exists());
}

/// A space in the data folder is escaped in the `file://` address.
#[test]
fn a_data_folder_with_a_space_opens_with_an_escaped_address() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let out = open_in(&base, &base.join("Career Reports"), ID);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let page = format!("{}/Career Reports/out/reports/{ID}.html", base.display());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("opened run page {ID} in your browser ({page})\n")
    );
    assert_eq!(
        std::fs::read_to_string(base.join("seen")).unwrap(),
        format!("file://{}\n", page.replace(' ', "%20"))
    );
}
