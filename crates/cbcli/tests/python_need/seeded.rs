//! The `seeded` home: the one the browser tests use (#2144). The tracked
//! seeder `xtask/src/bin/web-seed.rs` builds it, and each command then sees most
//! of the settings of the browser server, with its clock pinned to the minute.
//! Not set here: `CAREERBREW_CAREER_OPS_DIR` with its `package.json`, and the
//! fake `npm` on `PATH`. The pair key and backup folders lie elsewhere.
use crate::common::{self, Home};
use std::{fs, process::Command};

/// One Slack direct message: a normal file for `work feed add`.
const ASK: &str = r#"{"id": "slack:D9:1760877000.000900", "source": "slack", "kind": "dm", "at": "2026-10-19T08:50:00", "title": "DM from Sam: a synthetic ask", "actor": "other", "to_me": true, "thread": "slack:D9"}
"#;

/// Replaces the fresh records with the seeded ones and takes the home's
/// snapshot again.
pub fn fill(h: &mut Home) {
    let repo = common::repo();
    let live = h.home.parent().unwrap().to_owned();
    let text = |path: std::path::PathBuf| path.to_str().unwrap().to_owned();
    h.env = [
        ("CAREERBREW_PAIR_KEY_FILE", text(h.home.join("seeded-pair"))),
        ("CAREERBREW_BACKUP_DIRS", text(h.home.join("backups"))),
        (
            "CAREERBREW_CLAUDE_CONFIG",
            text(h.home.join(".claude.json")),
        ),
        (
            "CAREERBREW_CODEX_CONFIG",
            text(h.home.join(".codex/config.toml")),
        ),
        ("XDG_STATE_HOME", text(h.home.join(".local/state"))),
        ("CAREERBREW_EXTRA_KNOWLEDGE", "0".into()),
        ("CAREERBREW_LLM", "off".into()),
        ("CAREERBREW_NOTIFY", "off".into()),
        (
            "CAREERBREW_HTTP_FIXTURES",
            text(repo.join("tests/fixtures/http")),
        ),
        ("CB_SLACK", "synthetic-not-a-token".into()),
    ]
    .map(|(name, value)| (name.to_owned(), value))
    .into();
    fs::remove_dir_all(&h.data).unwrap();
    // The seeder takes piped owner input only in a marked test home.
    fs::write(live.join(".records.careerbrew-test-owner"), "").unwrap();
    let out = Command::new(web_seed(&repo))
        .arg(repo.join("tests/fixtures"))
        .env_clear()
        .current_dir(&repo)
        .envs(h.env.iter().map(|(name, value)| (name, value)))
        .env(common::MODEL_SERVERS, "")
        .env("PATH", format!("{}:/usr/bin:/bin", h.path))
        .env("HOME", &h.home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&h.data),
        )
        .env("CAREERBREW_WEB_SEED_TEST_BIN", common::BIN)
        .env(
            "CAREERBREW_NATIVE_PYTHON",
            std::path::Path::new(&h.path).join("python"),
        )
        .env("CAREERBREW_KEY_FILE", &h.key)
        .env("CAREERBREW_NOW", "2026-10-19T09:00")
        .env("CAREERBREW_POSTHOG_KEY", "")
        .env("CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:9")
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "America/New_York")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "the browser seed failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !std::path::Path::new(&h.path).join("attempt").exists(),
        "the browser seed tried to run Python or uv"
    );
    fs::write(h.home.join("sample"), ASK).unwrap();
    let snap = live.with_file_name("snap");
    fs::remove_dir_all(&snap).unwrap();
    common::copy_tree(&live, &snap);
}

/// Build the seeder of the browser suite. Cargo puts it beside the native
/// program; the folder of a test program differs between Cargo versions.
fn web_seed(repo: &std::path::Path) -> std::path::PathBuf {
    let built = Command::new(env!("CARGO"))
        .args(["build", "--quiet", "--locked", "-p", "careerbrew-xtask"])
        .args(["--bin", "web-seed"])
        .current_dir(repo)
        .status()
        .unwrap();
    assert!(built.success(), "web-seed did not build");
    std::path::Path::new(common::BIN).with_file_name("web-seed")
}
