//! Saved inputs from the handover audit (#2903).
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{repo, strict, with_env, Home, Setup};
use oracle::assert_same;

fn saved(files: &'static [(&'static str, &'static str)]) -> Home {
    strict("2026-11-20T09:00:00+00:00");
    oracle::prepare_setup(&Setup {
        id: "saved-files",
        cli: &[],
        files,
    })
}

fn tasks(files: &'static [(&'static str, &'static str)]) {
    for args in [
        &["work", "task-set", "t001", "--impact", "2"][..],
        &["work", "done", "t001", "1"],
        &["work", "impact", "t001", "--who", "ops"],
        &["work", "priority", "show"],
    ] {
        assert_same(&saved(files), args, true, "saved tasks");
    }
}

#[test]
fn windows_tasks() {
    tasks(&[
        (".plaintext", ""),
        ("work/tasks.yaml", "tasks:\r\n- id: t001\r\n  title: Sample\r\n  impact: 3\r\n  urgency: 3\r\n  estimate_h: 1.0\r\n"),
    ]);
}

#[test]
fn marked_tasks() {
    tasks(&[
        (".plaintext", ""),
        ("work/tasks.yaml", "\u{feff}tasks:\n- id: t001\n  title: Sample\n  impact: 3\n  urgency: 3\n  estimate_h: 1.0\n"),
    ]);
}

#[test]
fn empty_tasks() {
    tasks(&[(".plaintext", ""), ("work/tasks.yaml", "")]);
}

#[test]
fn ambiguous_tasks_leave_no_lock() {
    for args in [
        &["work", "task-set", "t001", "--impact", "2"][..],
        &["work", "done", "t001", "1"],
        &["work", "impact", "t001", "--who", "ops"],
    ] {
        let home = saved(&[
            (".plaintext", ""),
            ("work/tasks.yaml", "\u{feff}\u{feff}tasks: []\n"),
        ]);
        let out = oracle::native_stop(&home, args, "ambiguous marks");
        assert_eq!(out.code, Some(64), "{out:?}");
        assert!(!home.data.join("work/.tasks.yaml.lock").exists());
    }
}

#[test]
fn damaged_tasks_stop_before_locking() {
    const BROKEN: &str = "\u{feff}tasks: [\r\n";
    for args in [
        &["work", "task-set", "t001", "--impact", "2"][..],
        &["work", "done", "t001", "1"],
        &["work", "impact", "t001", "--who", "ops"],
    ] {
        let home = saved(&[(".plaintext", ""), ("work/tasks.yaml", BROKEN)]);
        let mut cmd = std::process::Command::new(common::BIN);
        common::base(&mut cmd, &home);
        let out = cmd.args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("work/tasks.yaml"));
        assert!(!home.data.join("work/.tasks.yaml.lock").exists());
        assert_eq!(
            std::fs::read(home.data.join("work/tasks.yaml")).unwrap(),
            BROKEN.as_bytes()
        );
    }
}

#[test]
fn saved_priorities() {
    let home = saved(&[
        (".plaintext", ""),
        ("settings.yaml", "\u{feff}project_priority: [sample]\n"),
    ]);
    assert_same(&home, &["work", "priority", "show"], true, "priority");
}

#[test]
fn marked_machine() {
    let home = saved(&[
        (".plaintext", ""),
        ("machine.yaml", "\u{feff}role: personal\nlabel: desk\n"),
    ]);
    assert_same(&home, &["machine", "set", "personal"], true, "machine");
}

#[test]
fn profile_fields() {
    for home in [
        saved(&[(".plaintext", ""), ("profile.yaml", "\u{feff}name: old\n")]),
        saved(&[
            (".plaintext", ""),
            ("profile.yaml", "--- # me\nname: old\n"),
        ]),
        saved(&[
            (".plaintext", ""),
            ("profile.yaml", "name:\n  old # keep\n"),
        ]),
    ] {
        assert_same(
            &home,
            &["data", "set", "profile.yaml", "--name", "sample"],
            true,
            "profile",
        );
    }
}

#[test]
fn missing_files() {
    for args in [
        ["work", "live", "start", "--sources", "missing.yaml"],
        ["work", "feed", "research", "sample", "missing.json"],
        ["work", "live", "start", "--sources", "concealed.yaml"],
        ["work", "feed", "research", "sample", "concealed.json"],
        [
            "work",
            "live",
            "start",
            "--sources",
            "//missing/./a\u{a0}b/",
        ],
        ["work", "feed", "research", "sample", "./missing//a'b/"],
    ] {
        let home = saved(&[(".plaintext", ""), ("sensitive-terms.txt", "concealed\n")]);
        assert_same(&home, &args, true, "missing input");
    }
}

#[test]
fn plugin_only() {
    let fixture = || {
        saved(&[
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\n"),
        ("plugins.lock.json", r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#),
        ("plugins/demo/careerbrew-plugin.yaml", "name: demo\nversion: '1'\nlive:\n  sources: sources.yaml\n"),
        ("plugins/demo/sources.yaml", "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  required: true\n  inbox: /nonexistent/synthetic-inbox.json\n"),
    ])
    };
    assert_same(
        &fixture(),
        &["work", "live", "status"],
        true,
        "plugin sources",
    );
    assert_same(
        &fixture(),
        &["work", "live", "status", "--json"],
        true,
        "plugin JSON",
    );
}

#[test]
fn init_paths() {
    for kind in ["trailing", "double", "leading", "relative"] {
        let mut home = saved(&[]);
        let root = home.data.display().to_string();
        let path = match kind {
            "trailing" => format!("{root}/"),
            "double" => root.replace("/data", "//data"),
            "leading" => format!("/{root}"),
            _ => {
                let up = "../".repeat(repo().ancestors().count() - 1);
                let relative = format!("{up}{}", root.trim_start_matches('/'));
                // Match before the temporary directory inside the relative path.
                home.aliases.insert(0, (relative.clone(), "<relative>"));
                relative
            }
        };
        with_env(&mut home, "CAREERBREW_HOME", &path);
        assert_same(&home, &["init"], true, kind);
    }
    let mut home = saved(&[(".plaintext", "")]);
    let path = format!("{}//", home.data.display());
    with_env(&mut home, "CAREERBREW_HOME", &path);
    assert_same(&home, &["init"], true, "plaintext trailing slashes");
}

#[test]
fn linked_tasks() {
    use std::os::unix::fs::symlink;

    for directory in [false, true] {
        for args in [
            &["work", "priority", "show"][..],
            &["work", "impact", "t001", "--who", "ops"],
            &["work", "task-set", "t001", "--impact", "2"],
            &["work", "done", "t001", "1"],
        ] {
            let home = saved(&[
                (".plaintext", ""),
                ("settings.yaml", "project_priority: [Sample]\n"),
                ("work/tasks.yaml", "tasks:\n- id: t001\n  title: Sample\n  impact: 3\n  urgency: 3\n  estimate_h: 1.0\n"),
            ]);
            let link = home
                .data
                .join(if directory { "work" } else { "work/tasks.yaml" });
            std::fs::rename(&link, link.with_file_name("original")).unwrap();
            symlink("original", &link).unwrap();
            common::keep(&home);
            if matches!(args[1], "task-set" | "done") {
                let out = common::observe(&home, args, &common::Side::Native);
                assert_eq!(out.code, Some(2), "{out:?}");
                assert!(link.is_symlink());
                assert!(!home.data.join("work/.tasks.yaml.lock").exists());
                continue;
            }
            assert_same(&home, args, true, "linked tasks");
            assert_eq!(link.is_symlink(), directory || args[1] == "priority");
        }
    }
}
