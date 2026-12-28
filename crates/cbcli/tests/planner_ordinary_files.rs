//! Issue #3071: one ordinary file or title does not stop the day planner.
//! Each case compares with a control home: the odd file or title changes
//! nothing in the exit code. Synthetic data only.

use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

const PLAIN_TASKS: &str =
    "tasks:\n- {id: t1, title: 'Ship the export', status: open, estimate_h: 1}\n";

fn put(home: &Path, name: &str, text: &str) {
    let path = home.join("data").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The exit code and everything the command said.
fn run(home: &Path, args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.join("data")),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00")
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), said)
}

fn home(settings: &str) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    put(temp.path(), ".plaintext", "");
    put(temp.path(), "settings.yaml", settings);
    put(temp.path(), "work/tasks.yaml", PLAIN_TASKS);
    temp
}

const NO_PAGES: &str = "timezone: Etc/UTC\nrun_pages: false\n";
const PAGES: &str = "timezone: Etc/UTC\n";

/// Runs `args` in a control home and in a home that `add` changed. Both must
/// be served with the same exit code. Returns the changed home and its output.
fn same_as_control(
    settings: &str,
    args: &[&str],
    add: &dyn Fn(&Path),
) -> (tempfile::TempDir, String) {
    let control = home(settings);
    let (want, said) = run(control.path(), args);
    assert_ne!(want, Some(64), "control {args:?}: {said}");
    let odd = home(settings);
    add(odd.path());
    let (got, said) = run(odd.path(), args);
    assert_eq!(got, want, "{args:?}: {said}");
    (odd, said)
}

fn allow_business_reads(home: &Path) {
    let dir = home.join("policy-plugin");
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = "name: test-policy\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic policy.\npolicy:\n  agent_may_read_business: true\n";
    std::fs::write(dir.join("careerbrew-plugin.yaml"), manifest).unwrap();
    let (code, said) = run(home, &["plugin", "add", dir.to_str().unwrap()]);
    assert_eq!(code, Some(0), "plugin add: {said}");
}

#[test]
fn a_real_task_title_link_or_field_reaches_the_draft_and_the_grade() {
    for (title, extra) in [
        ("Ship v2 of the export", ""),
        ("Export: retry on timeout", ""),
        ("Ship the café export", ""),
        ("Ship the export", ", links: ['https://example.invalid/x']"),
        ("Ship the export", ", color: blue"),
    ] {
        let tasks =
            format!("tasks:\n- {{id: t1, title: '{title}', status: open, estimate_h: 1{extra}}}\n");
        let add = |home: &Path| put(home, "work/tasks.yaml", &tasks);
        same_as_control(NO_PAGES, &["day", "pm-grade"], &add);
        let (odd, _) = same_as_control(NO_PAGES, &["day", "send"], &add);
        // A piped run shows no draft text unless the policy allows it.
        allow_business_reads(odd.path());
        let (_, said) = run(odd.path(), &["day", "send"]);
        // The draft writes the first letter small.
        let drafted = said.to_lowercase().contains(&title.to_lowercase());
        assert!(drafted, "{title}{extra}: {said}");
    }
}

#[test]
fn a_damaged_old_report_is_skipped_and_the_new_one_is_written_whole() {
    let damaged = [
        ("out/reports/day-plan-20261118-090000.json", ""),
        (
            "out/reports/day-plan-20261119-090000.json",
            "{\"run\": \"day-p",
        ),
    ];
    let add = |home: &Path| {
        for (name, text) in damaged {
            put(home, name, text);
        }
    };
    for args in [&["day", "plan"][..], &["day", "end"]] {
        let (odd, said) = same_as_control(PAGES, args, &add);
        let pages = odd.path().join("data/out/reports");
        for (name, text) in damaged {
            let kept = std::fs::read_to_string(odd.path().join("data").join(name)).unwrap();
            assert_eq!(kept, text, "{args:?}: {said}");
        }
        let mut written = 0;
        for entry in std::fs::read_dir(&pages).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            assert!(!name.ends_with(".tmp"), "{name}");
            // `day end` names its page after the whole run: `work-day`.
            let own = name.starts_with("day-") || name.starts_with("work-day-");
            if own && name.contains("-20261120-") && name.ends_with(".json") {
                assert!(is_json(&path), "{args:?}: {name}");
                assert!(path.with_extension("html").is_file(), "{args:?}: {name}");
                written += 1;
            }
        }
        assert!(written > 0, "{args:?} wrote no report: {said}");
    }
}

fn is_json(path: &Path) -> bool {
    let text = std::fs::read(path).unwrap();
    serde_json::from_slice::<serde_json::Value>(&text).is_ok()
}

#[test]
fn a_new_report_never_takes_the_name_of_a_damaged_one() {
    let base = "out/reports/day-plan-20261120-090000";
    // A write number saved as text counts like a number.
    for seq in ["1", "\"1\""] {
        let good = format!(r#"{{"at":"2026-11-20T09:00:00+00:00","run":"day-plan","seq":{seq}}}"#);
        let files = [
            (format!("{base}.json"), good.as_str()),
            (format!("{base}.html"), "good page\n"),
            (format!("{base}-2.json"), "{"),
            (format!("{base}-2.html"), "old page\n"),
        ];
        let add = |home: &Path| {
            for (name, text) in &files {
                put(home, name, text);
            }
        };
        let (odd, said) = same_as_control(PAGES, &["day", "plan"], &add);
        let data = odd.path().join("data");
        for (name, text) in &files {
            let kept = std::fs::read_to_string(data.join(name)).unwrap();
            assert_eq!(&kept, text, "{name}: {said}");
        }
        assert!(is_json(&data.join(format!("{base}-3.json"))), "{said}");
    }
}

#[test]
fn a_sync_copy_in_the_day_folder_is_ignored() {
    let add = |home: &Path| {
        put(home, "day/log-2026-11-19 2.md", "a copy\n");
        put(home, "day/log-2026-11-20 (1).md", "a copy\n");
        put(home, "day/plan-2026-11-20 2.json", "{");
        put(home, "day/work-2026-11-20.sync-conflict-1.json", "{");
    };
    for args in [
        &["day", "start"][..],
        &["day", "check"],
        &["day", "update"],
        &["day", "run"],
        &["day", "plan"],
        &["day", "send"],
    ] {
        same_as_control(NO_PAGES, args, &add);
    }
}

#[test]
fn a_link_in_a_folder_without_day_input_is_ignored() {
    let add = |home: &Path| {
        let repo = home.join("data/learn/replay/repo");
        std::fs::create_dir_all(&repo).unwrap();
        symlink("missing", repo.join("link")).unwrap();
        symlink(&repo, home.join("data/library")).unwrap();
        std::fs::create_dir_all(home.join("data/day")).unwrap();
        symlink("missing", home.join("data/day/latest")).unwrap();
    };
    for args in [
        &["day", "start"][..],
        &["day", "check"],
        &["day", "plan"],
        &["day", "send"],
        &["day", "pm-grade"],
    ] {
        same_as_control(NO_PAGES, args, &add);
    }
}

#[test]
fn a_linked_settings_file_is_followed() {
    let add = |home: &Path| {
        let real = home.join("settings.yaml");
        std::fs::rename(home.join("data/settings.yaml"), &real).unwrap();
        symlink(&real, home.join("data/settings.yaml")).unwrap();
    };
    for args in [&["day", "check"][..], &["day", "plan"], &["day", "send"]] {
        same_as_control(NO_PAGES, args, &add);
    }
}
