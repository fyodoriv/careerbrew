//! The `/api/changes` version: `server.files_version(CHANGE_DIRS)`.
//!
//! A hash of file names, inodes, sizes and mtimes (never content) under the
//! watched folders and root goals, settings, mail, plugin lock and review files.

use sha2::{Digest, Sha256};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// Paths whose writes change the live views.
pub const CHANGE_DIRS: &[&str] = &[
    "work",
    "day",
    "drafts",
    "plugins",
    "plugins.lock.json",
    "goals.yaml",
    "settings.yaml",
    "mail.yaml",
    "review.jsonl",
];

/// Locks, the server's own state and the watcher's bookkeeping: no view input.
pub const CHANGE_SKIP: &[&str] = &[
    "web.json",
    "web-token.json",
    "web.lock",
    "inbox.lock",
    "watch.lock",
    "watch.loop.lock",
    "watch.run.lock",
    "watch.json",
    "cursors.json",
    ".cursors.json.lock",
    "telemetry.json",
    "telemetry.lock",
    "telemetry-ask.lock",
    "feed-cycle.json",
    "loops.json",
];

/// The PM draft the Day log view showed: only a save reads it back.
pub const CHANGE_SKIP_PREFIXES: &[&str] = &["pm-shown-"];

fn pm_sent_lock(name: &str) -> bool {
    // \.pm-sent-[0-9]{4}-[0-9]{2}-[0-9]{2}\.lock
    let Some(rest) = name
        .strip_prefix(".pm-sent-")
        .and_then(|r| r.strip_suffix(".lock"))
    else {
        return false;
    };
    let b = rest.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

fn row(path: &Path, name: &str, prefix: &str, rows: &mut Vec<String>) {
    if CHANGE_SKIP.contains(&name)
        || CHANGE_SKIP_PREFIXES.iter().any(|p| name.starts_with(p))
        || name.ends_with(".tmp")
    {
        return;
    }
    // `DirEntry.stat()` follows a symlink; a file removed while we scan is gone.
    let Ok(st) = std::fs::metadata(path) else {
        return;
    };
    if prefix == "day/" && st.size() == 0 && (name == ".pm-edits.jsonl.lock" || pm_sent_lock(name))
    {
        return;
    }
    if prefix == "work/"
        && matches!(name, ".tasks.yaml.lock" | ".projects.yaml.lock")
        && st.size() == 0
    {
        return;
    }
    if prefix == "work/feed/" && name == ".lock" && st.size() == 0 {
        return;
    }
    let mtime_ns = i128::from(st.mtime()) * 1_000_000_000 + i128::from(st.mtime_nsec());
    rows.push(format!(
        "{prefix}{name}:{}:{}:{mtime_ns}\n",
        st.ino(),
        st.size()
    ));
}

fn scan(base: &Path, prefix: &str, rows: &mut Vec<String>, skip_logs: bool) {
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        // Review history must be a regular file. A link to the original
        // file and a dangling link must both invalidate a cached decision.
        if prefix.is_empty() && name == "review.jsonl" && !kind.is_file() {
            rows.push("invalid:review.jsonl\n".to_owned());
            continue;
        }
        // The reminder reader refuses links, even to the same inode.
        if kind.is_symlink()
            && matches!(
                (prefix, name.as_str()),
                ("work/", "ai-budget.json" | "outlook-auth.json")
                    | ("day/", "calendars.yaml")
                    | ("", "mail.yaml")
            )
        {
            rows.push(format!("linked:{prefix}{name}\n"));
        }
        if kind.is_dir() {
            if !skip_logs || name != "logs" {
                scan(&path, &format!("{prefix}{name}/"), rows, false);
            }
        } else if std::fs::metadata(&path).is_ok_and(|m| m.is_file()) {
            row(&path, &name, prefix, rows);
        }
    }
}

/// Hash the selected top-level paths without scanning unrelated root files.
pub fn files_version(root: &Path, dirs: &[&str]) -> String {
    let mut rows = Vec::new();
    for dir in dirs {
        let base = root.join(dir);
        if matches!(
            *dir,
            "mail.yaml" | "review.jsonl" | "plugins.lock.json" | "plugins"
        ) && base.is_symlink()
        {
            rows.push(format!("linked:{dir}\n"));
        } else if matches!(
            *dir,
            "goals.yaml" | "settings.yaml" | "mail.yaml" | "review.jsonl" | "plugins.lock.json"
        ) {
            row(&base, dir, "", &mut rows);
        } else if base.is_dir() {
            if matches!(*dir, "work" | "day") && base.is_symlink() {
                rows.push(format!("linked:{dir}/\n"));
            }
            scan(&base, &format!("{dir}/"), &mut rows, false);
        }
    }
    digest(rows)
}

/// The response cache watches settings and the entire data root, except its event log.
pub fn cache_version(root: &Path) -> String {
    let mut rows = Vec::new();
    scan(root, "", &mut rows, true);
    digest(rows)
}

fn digest(mut rows: Vec<String>) -> String {
    rows.sort();
    let digest = Sha256::digest(rows.concat().as_bytes());
    format!("{digest:x}")[..16].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_work_views_subscribe_to_live_changes() {
        let web = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src");
        for (file, api) in [
            ("views.tsx", "api.today"),
            ("views.tsx", "api.week("),
            ("views.tsx", "api.focusBlock("),
            ("views.tsx", "api.feedAsksUpTo("),
            ("useDayLog.ts", "api.daylog"),
            ("useDayLog.ts", "api.inboxItems"),
            ("notifications.tsx", "api.notifications"),
            ("standup.tsx", "api.standup"),
        ] {
            let source = std::fs::read_to_string(web.join(file)).unwrap();
            assert!(
                source.lines().any(|line| line.contains("useData")
                    && line.contains(api)
                    && line.contains("live: true")),
                "{api} must refresh when the change version moves"
            );
        }
    }

    #[test]
    fn settings_appear_once_even_when_their_contents_are_unreadable() {
        use std::os::unix::fs::PermissionsExt;

        // Intentional difference from Python (#3376). Only file metadata matters.
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("settings.yaml");
        let poll = || files_version(home.path(), CHANGE_DIRS);
        let missing = poll();
        assert_eq!(poll(), missing);
        std::fs::write(&path, "project_priority: [beta]\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        let present = poll();
        assert_ne!(present, missing);
        assert_eq!(poll(), present);
    }

    #[test]
    fn adding_the_first_goal_moves_the_live_version() {
        // Intentional difference from Python. Only the root goal file changes.
        let home = tempfile::tempdir().unwrap();
        let root = home.path();
        let before = files_version(root, CHANGE_DIRS);
        std::fs::write(
            root.join("goals.yaml"),
            "long_term:\n- {id: lead, text: Lead a team}\n",
        )
        .unwrap();
        assert_ne!(files_version(root, CHANGE_DIRS), before);
    }

    #[test]
    fn plugin_refresh_moves_both_versions() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path();
        std::fs::create_dir_all(root.join("plugins/sample")).unwrap();
        let versions = || (files_version(root, CHANGE_DIRS), cache_version(root));
        for file in ["plugins.lock.json", "plugins/sample/sources.yaml"] {
            let path = root.join(file);
            std::fs::write(&path, "{}").unwrap();
            let before = versions();
            std::fs::write(&path, "{}\n").unwrap();
            let after = versions();
            assert_ne!(before.0, after.0, "poll ignored {file}");
            assert_ne!(before.1, after.1, "cache ignored {file}");
            assert_eq!(after, versions());
        }
    }

    #[test]
    fn new_day_results_move_both_versions() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path();
        std::fs::create_dir(root.join("day")).unwrap();
        let versions = || (files_version(root, CHANGE_DIRS), cache_version(root));
        let before = versions();
        std::fs::write(
            root.join("day/2026-11-30.jsonl"),
            r#"{"id":"note:synthetic","kind":"evidence"}"#,
        )
        .unwrap();
        let after = versions();
        assert_ne!(before.0, after.0);
        assert_ne!(before.1, after.1);
    }

    #[test]
    fn skip_rules_follow_the_python_version() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("day")).unwrap();
        std::fs::create_dir_all(root.join("work/feed")).unwrap();
        std::fs::write(root.join("work/a.json"), "x").unwrap();
        let before = files_version(root, CHANGE_DIRS);
        for name in [
            "day/web.json",
            "day/pm-shown-2026-11-20.json",
            "day/x.tmp",
            "day/.pm-sent-2026-11-20.lock",
            "day/.pm-edits.jsonl.lock",
            "work/feed/.lock",
            "work/.tasks.yaml.lock",
            "work/.projects.yaml.lock",
        ] {
            std::fs::write(root.join(name), "").unwrap();
        }
        assert_eq!(files_version(root, CHANGE_DIRS), before);
        std::fs::write(root.join("day/.pm-sent-2026-11-2x.lock"), "").unwrap();
        assert_ne!(files_version(root, CHANGE_DIRS), before);
        assert!(pm_sent_lock(".pm-sent-2026-11-20.lock"));
        assert!(!pm_sent_lock(".pm-sent-2026-1-200.lock"));
    }
}
