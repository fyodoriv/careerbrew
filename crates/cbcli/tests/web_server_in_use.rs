//! `config show` says when `web_server: native` cannot run here (#1499).

use std::process::Command;

const NOTE: &str = "(python serves now: native needs a built web app and no team settings)";

/// The `web_server` row of `config show` in a checkout with or without a
/// built web app.
fn row(value: Option<&str>, built: bool) -> String {
    let dir = tempfile::tempdir().unwrap();
    let (data, repo) = (dir.path().join("data"), dir.path().join("repo"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(repo.join("web/dist")).unwrap();
    std::fs::write(data.join(".plaintext"), "").unwrap();
    if let Some(value) = value {
        std::fs::write(data.join("settings.yaml"), format!("web_server: {value}\n")).unwrap();
    }
    if built {
        std::fs::write(repo.join("web/dist/index.html"), "<p>app</p>").unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(["config", "show"])
        .env_clear()
        .env("HOME", dir.path())
        .env("CAREERBREW_HOME", &data)
        .env("CAREERBREW_NATIVE_REPO", &repo)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    let line = text.lines().find(|line| line.starts_with("web_server "));
    line.unwrap().to_owned()
}

#[test]
fn config_show_says_which_web_server_is_in_use() {
    assert!(row(Some("native"), false).ends_with(NOTE));
    for (value, built) in [
        (Some("native"), true),
        (Some("python"), false),
        (None, false),
    ] {
        assert!(!row(value, built).contains(NOTE), "{value:?} {built}");
    }
}
