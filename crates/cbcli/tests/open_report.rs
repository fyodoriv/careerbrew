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

/// With a built web app `open --report` opens the newest page there. The
/// address holds the sign-in token; the output does not. A script stands for
/// the web server.
#[test]
fn a_built_web_app_opens_the_newest_page_with_its_token() {
    const NEWER: &str = "review-20261130-100000";
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let data = base.join("data");
    let pages = data.join("out/reports");
    std::fs::create_dir_all(&pages).unwrap();
    std::fs::write(data.join(".plaintext"), "").unwrap();
    for (id, run, seq) in [(ID, "start", 1), (NEWER, "review", 2)] {
        let summary = format!(
            "{{\"id\": \"{id}\", \"run\": \"{run}\", \"at\": \"2026-11-30T09:00:00+00:00\", \"seq\": {seq}}}"
        );
        std::fs::write(pages.join(format!("{id}.json")), summary).unwrap();
        std::fs::write(pages.join(format!("{id}.html")), "<p>page</p>").unwrap();
    }
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::fs::write(data.join("settings.yaml"), format!("serve_port: {port}\n")).unwrap();
    let dist = base.join("repo/web/dist");
    std::fs::create_dir_all(&dist).unwrap();
    std::fs::write(dist.join("index.html"), "").unwrap();
    for (name, body) in [
        ("server", "echo $$ > \"$HOME/pid\"\nexec /bin/sleep 40"),
        ("browser", "echo \"$1\" >> \"$HOME/seen\""),
    ] {
        let path = base.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let pid = base.join("pid");
    let started = pid.clone();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        while !started.is_file() {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let held = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
        for stream in held.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0u8; 4096]);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"ok\": true}");
        }
    });
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(["open", "--report", "latest"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin")
        .env("HOME", &base)
        .env("BROWSER", base.join("browser"))
        .env("CAREERBREW_HOME", &data)
        .env("CAREERBREW_KEY_FILE", base.join("backup.key"))
        .env("CAREERBREW_ENCRYPT", "off")
        .env("CAREERBREW_NATIVE_REPO", base.join("repo"))
        .env("CAREERBREW_WEB_BIN", base.join("server"))
        .env("CAREERBREW_WEB_DIST", &dist)
        .env("CAREERBREW_NATIVE_PYTHON", "/bin/sh")
        .env("DO_NOT_TRACK", "1")
        .output()
        .unwrap();
    let server = std::fs::read_to_string(&pid).unwrap_or_default();
    let _ = Command::new("/bin/kill").arg(server.trim()).status();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        said.starts_with(&format!("opened run page {NEWER} ")),
        "{said}"
    );
    assert!(!said.contains("token"), "{said}");
    let opened = std::fs::read_to_string(base.join("seen")).unwrap();
    let record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(data.join("day/web-token.json")).unwrap()).unwrap();
    let token = record["token"].as_str().unwrap();
    assert!(!token.trim().is_empty());
    assert!(!said.contains(token) && !String::from_utf8_lossy(&out.stderr).contains(token));
    let want = format!("http://127.0.0.1:{port}/#/reports/{NEWER}&token={token}\n");
    assert!(
        opened == want,
        "expected the newest report with this server's token"
    );
}
