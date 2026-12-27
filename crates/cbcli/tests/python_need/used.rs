//! The `used` home: made-up data of every kind the app writes in daily use
//! (#1995). The fresh homes hold little, so a step that refuses a home
//! because of one more file looks native there. `used.json` holds each file
//! as the app wrote it, from synthetic words only.
use crate::common::{self, Home};
use careerbrew_vault::{store::Store, synthetic::key_for_data};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

/// The calendar `day/calendars.yaml` names. It sits in the home folder.
const CALENDAR: &str = "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:sample-1\nSUMMARY:Sample sync\nDTSTART:20261203T190000Z\nDTEND:20261203T193000Z\nEND:VEVENT\nEND:VCALENDAR\n";

/// Each file under the data root, by its path there.
pub fn files() -> BTreeMap<String, String> {
    serde_json::from_str(include_str!("used.json")).unwrap()
}

/// Writes the files through the store, so each is sealed as the app seals it,
/// and takes the home's snapshot again.
pub fn fill(h: &Home) {
    let keys = |create| key_for_data(&h.data, Path::new(&h.key), create);
    let store = Store::new(&h.data, true, &keys);
    for (rel, text) in files() {
        let path = h.data.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // A lock file holds no data and is never sealed.
        if text.is_empty() {
            std::fs::write(&path, "").unwrap();
        } else {
            // A replay reads this repository by its full path.
            let text = if path.ends_with("learn/alpha/manifest.json") {
                let repo = h.home.join("sample-repo");
                text.replace("~/sample-repo", repo.to_str().unwrap())
            } else {
                text
            };
            store.write_text(&path, &text).unwrap();
        }
    }
    std::fs::write(h.home.join("sample.ics"), CALENDAR).unwrap();
    // The draft, proof and lesson cases name this file.
    std::fs::write(h.home.join("sample"), "{\"channels\": []}\n").unwrap();
    // A paired machine keeps its key outside the data folder. A copy of the
    // home's own key has the right shape.
    let config = h.home.join(".config/careerbrew");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::copy(&h.key, config.join("pair.key")).unwrap();
    repository(&h.home.join("sample-repo"));
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    common::copy_tree(live, &snap);
}

/// The repository that the git source, the bets and the learn project name.
/// Its last commit is a small squash merge with a test, for a replay task.
fn repository(dir: &Path) {
    std::fs::create_dir_all(dir.join("tests")).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("/usr/bin/git")
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            // Both dates enter the commit id and the collected evidence.
            .env("GIT_AUTHOR_DATE", "2026-01-12T12:00:00Z")
            .env("GIT_COMMITTER_DATE", "2026-01-12T12:00:00Z")
            .args(["-c", "user.name=fixture"])
            .args(["-c", "user.email=sample@example.invalid"])
            // Background maintenance would remove its lock file while the
            // home is copied, and the copy would fail.
            .args(["-c", "maintenance.auto=false", "-c", "gc.auto=0"])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    write("deploy.py", "def deploy():\n    return 'synthetic'\n");
    git(&["add", "deploy.py"]);
    git(&["commit", "-qm", "chore: start"]);
    write(
        "deploy.py",
        "def deploy():\n    return 'synthetic deploy'\n",
    );
    write(
        "tests/test_deploy.py",
        "def test_deploy():\n    assert True\n",
    );
    git(&["add", "deploy.py", "tests/test_deploy.py"]);
    git(&["commit", "-qm", "feat: name the synthetic deploy (#7)"]);
}
