//! Native answers for bad hours and dates, promotion gaps, a corporate-role
//! machine, the web server setting, and the shared session rules.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

/// A synthetic plain home with these files.
fn home(files: &[(&str, &str)]) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    for (name, text) in [(".plaintext", "")].iter().chain(files) {
        let path = temp.path().join("data").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    temp
}

fn native(home: &Path, args: &[&str]) -> Output {
    command(home, args).output().unwrap()
}

fn command(home: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
    command
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.join("data")),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00")
        .env("TZ", "UTC");
    command
}

fn said(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn bad_hours_and_dates_are_refused_and_nothing_is_written() {
    let tasks = "tasks:\n- {id: t001, title: Synthetic, impact: 3, urgency: 3, estimate_h: 1, \
                 competencies: [], status: open}\n";
    let temp = home(&[("work/tasks.yaml", tasks)]);
    for (hours, message) in [("0", "hours must be"), ("-3", "not -3.0")] {
        let out = native(temp.path(), &["work", "done", "t001", hours]);
        assert_eq!(out.status.code(), Some(2), "{hours} {}", said(&out));
        assert!(said(&out).contains(message), "{hours} {}", said(&out));
    }
    let out = native(temp.path(), &["work", "task", "x", "--due", "notadate"]);
    assert_eq!(out.status.code(), Some(2), "{}", said(&out));
    assert_eq!(
        said(&out),
        "error: due must be a date like 2026-10-21, not 'notadate'\n"
    );
    let link = ["--link", "https://example.test/x"];
    let long = [&["work", "task", "x", "--hours", "500"][..], &link].concat();
    let out = native(temp.path(), &long);
    assert_eq!(out.status.code(), Some(2), "{}", said(&out));
    assert_eq!(
        said(&out),
        "error: hours must be a number from 0.05 to 200, not 500.0\n"
    );
    let kept = std::fs::read_to_string(temp.path().join("data/work/tasks.yaml")).unwrap();
    assert_eq!(kept, tasks);

    let padded = native(
        temp.path(),
        &[
            "work",
            "task",
            "Synthetic",
            "--due",
            "20261021  ",
            "--why",
            "Synthetic proof",
        ],
    );
    assert_eq!(padded.status.code(), Some(0), "{}", said(&padded));
    let saved = std::fs::read_to_string(temp.path().join("data/work/tasks.yaml")).unwrap();
    let tasks = careerbrew_setup::value::yaml_read(&saved).unwrap();
    assert_eq!(tasks["tasks"][1]["due"], "20261021  ");
}

#[test]
fn promotion_gaps_rank_by_priority_and_old_evidence_counts_half() {
    let row = |id: &str, title: &str, tag: &str, at: &str| {
        format!(r#"{{"id":"{id}","title":"{title}","tags":["{tag}"],"at":"{at}"}}"#) + "\n"
    };
    let recent = "2026-11-01T00:00:00+00:00";
    let mut log = (0..30)
        .map(|i| row(&format!("s{i}"), "feat: shipped thing", "delivery", recent))
        .collect::<String>();
    log += &row("d", "Wrote design doc for queue", "design", recent);
    for (at, leadership) in [(recent, "50%"), ("2020-01-01T00:00:00+00:00", "25%")] {
        let log = log.clone() + &row("m", "Mentored a new hire", "leadership", at);
        let temp = home(&[("work/evidence.jsonl", &log)]);
        let args = [
            "work",
            "gaps",
            "--ladder",
            "generic-swe",
            "--level",
            "senior",
        ];
        let out = native(temp.path(), &args);
        assert_eq!(out.status.code(), Some(0), "{}", said(&out));
        let text = said(&out);
        let line = |id: &str| {
            text.lines()
                .find(|l| l.split_whitespace().nth(1) == Some(id))
        };
        assert_eq!(line("delivery"), None, "{text}");
        assert!(line("design").unwrap().contains("coverage 33%"), "{text}");
        let coverage = format!("coverage {leadership}");
        assert!(line("leadership").unwrap().contains(&coverage), "{text}");
        let priorities = text
            .lines()
            .map(|l| {
                let rest = l.split("priority ").nth(1).unwrap();
                rest.split_whitespace()
                    .next()
                    .unwrap()
                    .parse::<f64>()
                    .unwrap()
            })
            .collect::<Vec<_>>();
        assert!(priorities.windows(2).all(|p| p[0] >= p[1]), "{text}");
    }
}

#[test]
fn the_public_card_check_runs_on_a_corporate_machine() {
    let temp = home(&[("machine.yaml", "role: corporate\n")]);
    let out = native(temp.path(), &["cards", "public-check"]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
}

#[test]
fn the_web_server_setting_takes_native_alone() {
    let team: &[(&str, &str)] = &[
        (
            "plugins.lock.json",
            r#"{"plugins":{"sample":{"name":"sample","version":"1.0.0"}}}"#,
        ),
        (
            "plugins/sample/careerbrew-plugin.yaml",
            "name: sample\nversion: 1.0.0\nteam_settings: teams.yaml\n",
        ),
        ("plugins/sample/teams.yaml", "team-a: {}\n"),
    ];
    let saved: &[(&str, &str)] = &[("settings.yaml", "web_server: python\n")];
    for (files, value, source) in [
        (&[][..], "native", "default"),
        (team, "native", "default"),
        (saved, "python", "settings.yaml"),
    ] {
        let temp = home(files);
        let out = native(temp.path(), &["config", "show"]);
        assert_eq!(out.status.code(), Some(0), "{}", said(&out));
        let text = said(&out);
        let row = text.lines().find(|l| l.starts_with("web_server ")).unwrap();
        let words: Vec<_> = row.split_whitespace().take(3).collect();
        assert_eq!(words, ["web_server", value, source], "{row}");
        assert!(row.contains("(a saved `python` value is ignored)"), "{row}");
    }
    let temp = home(&[]);
    let out = native(temp.path(), &["config", "set", "web_server", "python"]);
    assert_eq!(out.status.code(), Some(2), "{}", said(&out));
    assert!(said(&out).contains("web_server: use one of native\n"));
    assert!(!temp.path().join("data/settings.yaml").exists());
}

/// Why the shared sessions block is not one block in both skills.
fn drift(texts: &[String; 2]) -> bool {
    let blocks = texts.each_ref().map(|text| {
        text.split("<!-- careerbrew:shared-sessions:start -->\n")
            .skip(1)
            .map(|part| part.split_once("<!-- careerbrew:shared-sessions:end -->"))
            .collect::<Vec<_>>()
    });
    match (&blocks[0][..], &blocks[1][..]) {
        ([Some((work, _))], [Some((indie, _))]) => work != indie,
        _ => true,
    }
}

#[test]
fn work_and_indie_keep_one_shared_sessions_block() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();
    let skills = ["careerbrew-work-day", "careerbrew-indie"].map(|name| {
        let file = format!("skills/{name}/SKILL.md");
        assert!(read("commands/work.md").contains(&file), "{file}");
        read(&file)
    });
    assert!(!drift(&skills));
    let start = "<!-- careerbrew:shared-sessions:start -->\n";
    let end = "<!-- careerbrew:shared-sessions:end -->";
    for side in 0..2 {
        for edited in [
            skills[side].replace("Re-title on every state change", "Keep the first title"),
            skills[side].replace(start, ""),
            format!("{}\n{start}extra\n{end}\n", skills[side]),
        ] {
            let mut texts = skills.clone();
            texts[side] = edited;
            assert!(drift(&texts), "side {side}");
        }
    }
}

#[test]
fn the_exercise_check_runs_on_a_corporate_machine() {
    let temp = home(&[("machine.yaml", "role: corporate\n")]);
    let tools = temp.path().join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let interpreter = tools.join("python3");
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../knowledge/exercises/008-valid-sudoku.yaml")
        .canonicalize()
        .unwrap();
    for accepted in [true, false] {
        let rows: Vec<_> = (0..6)
            .map(|i| serde_json::json!({"i": i, "ok": accepted || i > 0}))
            .collect();
        let reply = serde_json::json!({"results": rows, "scale": []});
        let script = format!(
            "#!/bin/sh\ncase \"$(/bin/cat)\" in\n*'\"function\":\"is_valid_sudoku\"'*) printf '%s\\n' '{reply}' ;;\n*) exit 3 ;;\nesac\n"
        );
        std::fs::write(&interpreter, script).unwrap();
        std::fs::set_permissions(&interpreter, std::fs::Permissions::from_mode(0o700)).unwrap();
        let out = command(temp.path(), &["exercises", "check", file.to_str().unwrap()])
            .env("CAREERBREW_NATIVE_REPO", temp.path())
            .env("PATH", &tools)
            .output()
            .unwrap();
        let text = said(&out);
        let problems = i32::from(!accepted);
        assert_eq!(out.status.code(), Some(problems), "{text}");
        assert!(
            text.contains(&format!("1 checked, {problems} problem")),
            "{text}"
        );
        if !accepted {
            assert!(
                text.contains("valid-sudoku: reference solution fails tests [0]"),
                "{text}"
            );
        }
    }
}
