//! #2148: a refused input says what is wrong and what to do next. On a
//! made-up home whose files are lists, each refusal of a
//! direct run prints the ledger sentences of its command before the
//! machine-read line.
mod common;

use std::process::Command;

/// Commands that refuse such a home.
const COMMANDS: &str = "actions,checklist,config show,cards stats,cards review,goals show,\
drill list,library list,teach next,work collect,work gaps,work plan,work standup,work focus,\
work project list,day log,day inbox,day end,day wrap,day suggestions,indie review,indie scan,\
peer export,report latest,report list,ladder list,privacy scan,mail scan,jobs strategy,review";

/// Files that each hold a list where the commands read a map.
const DAMAGED: &str = "settings.yaml,machine.yaml,profile.yaml,goals.yaml,plugins.lock.json,\
work/connectors.yaml,work/sources.yaml,work/projects.yaml,work/goals.yaml,work/tasks.yaml,\
jobs/strategy.yaml,indie/projects.yaml,indie/bets.yaml";

#[test]
fn twenty_refused_commands_print_their_sentence() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    for file in DAMAGED.split(',') {
        let path = data.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "[]\n").unwrap();
    }
    std::fs::write(data.join(".plaintext"), "").unwrap();
    let ledger = include_str!("../../../config/handover-ledger.csv");
    let mut refused = Vec::new();
    for command in COMMANDS.split(',') {
        let output = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .args(command.split(' '))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir.path())
            .env("CAREERBREW_HOME", &data)
            .env("CAREERBREW_KEY_FILE", dir.path().join("backup.key"))
            .env("CAREERBREW_LLM", "off")
            .env("CAREERBREW_NOTIFY", "off")
            .env("DO_NOT_TRACK", "1")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        if output.status.code() != Some(64) {
            continue;
        }
        let stderr = String::from_utf8(output.stderr).unwrap();
        let name = command.replace(' ', ".");
        let (sentences, last) = stderr.trim_end().rsplit_once('\n').unwrap_or(("", &stderr));
        assert!(last.starts_with("native: unsupported "), "{name}: {stderr}");
        assert!(!sentences.is_empty(), "{name}: no sentence");
        for line in sentences.lines() {
            let text = line.strip_prefix("refused: ").expect("a sentence line");
            let text = text.strip_prefix("- ").unwrap_or(text);
            assert!(
                text == "this input is not supported."
                    || text == "possible causes; it may be none of these:"
                    || ledger.contains(text)
                    || ledger.contains(&text.replace('"', "\"\"")),
                "{name}: {text}"
            );
        }
        refused.push(name);
    }
    assert!(refused.len() >= 20, "only {}: {refused:?}", refused.len());
}

/// Commands whose refusal site names its own row, with a part of that row.
const NAMED: &[(&[&str], &str)] = &[
    (&["jobs", "hours", "1_0"], "plain digits"),
    (
        &["jobs", "hours", "1", "--date", "2026-1-1"],
        "Give the date as YYYY-MM-DD",
    ),
    (
        &["work", "task", "t", "--hours", "500"],
        "The hours are outside",
    ),
    (
        &["work", "task", "t", "--due", "soon"],
        "The due date is not",
    ),
    (
        &["day", "plan", "--date", "nope"],
        "The requested day is not",
    ),
    (
        &["day", "update", "s", "--handled", "x"],
        "The --handled value is not",
    ),
    (
        &[
            "day",
            "update",
            "s",
            "--handled",
            "checkout:/work/My Project",
        ],
        "The --handled value holds a space",
    ),
    (&["ops", "status"], "CAREERBREW_CAREER_OPS_DIR is not"),
    (&["plugin", "add", ""], "The plugin source is empty"),
    (&["plugin", "add", "~/source"], "has no install record"),
    (
        &["plugin", "add", "https://example.invalid/team.git"],
        "Git settings block this transport",
    ),
];

#[test]
fn a_named_refusal_prints_its_row_alone() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join(".plaintext"), "").unwrap();
    // A plugin folder that no lock entry records, and a source of that name.
    std::fs::create_dir_all(data.join("plugins/team-plugin")).unwrap();
    std::fs::create_dir_all(dir.path().join("source")).unwrap();
    std::fs::write(
        dir.path().join("source/careerbrew-plugin.yaml"),
        "name: team-plugin\nversion: '1'\n",
    )
    .unwrap();
    for (args, part) in NAMED {
        let output = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .args(*args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir.path())
            .env("CAREERBREW_HOME", &data)
            .env("CAREERBREW_KEY_FILE", dir.path().join("backup.key"))
            .env("CAREERBREW_CAREER_OPS_DIR", "not-absolute")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("CAREERBREW_LLM", "off")
            .env("CAREERBREW_NOTIFY", "off")
            .env("DO_NOT_TRACK", "1")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(64), "{args:?}: {stderr}");
        let lines: Vec<&str> = stderr.lines().collect();
        assert_eq!(lines.len(), 3, "{args:?}: {stderr}");
        assert_eq!(lines[0], "refused: this input is not supported.");
        assert!(
            lines[1].starts_with("refused: - ") && lines[1].contains(part),
            "{args:?}: {stderr}"
        );
    }
}

/// A part that names no row, or two, would print every cause of the command.
#[test]
fn each_blamed_part_names_one_ledger_row() {
    fn sources(dir: &std::path::Path, text: &mut String) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, text);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                *text += &std::fs::read_to_string(path).unwrap();
            }
        }
    }
    let mut text = String::new();
    sources(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut text,
    );
    let rows: Vec<&str> = include_str!("../../../config/handover-ledger.csv")
        .lines()
        .filter(|line| line.ends_with(",refuse,"))
        .collect();
    let parts: Vec<&str> = text
        .split("blame(\"")
        .skip(1)
        .filter_map(|rest| rest.split_once('"').map(|(part, _)| part))
        .collect();
    // Each site needs its run above: a row of another command would not print.
    assert_eq!(parts.len(), NAMED.len(), "{parts:?}");
    for part in parts {
        let found = rows.iter().filter(|row| row.contains(part)).count();
        assert_eq!(found, 1, "{part}");
    }
}

/// Python takes `/./` in these paths, so the program serves them too.
#[test]
fn a_dot_step_in_a_home_path_is_served() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(base.join("data")).unwrap();
    std::fs::write(base.join("data/.plaintext"), "").unwrap();
    let base = base.to_str().unwrap();
    let run = |args: &[&str], step: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", format!("{base}{step}"))
            .env("CAREERBREW_HOME", format!("{base}{step}/data"))
            .env("CAREERBREW_KEY_FILE", format!("{base}{step}/backup.key"))
            .env("CAREERBREW_LLM", "off")
            .env("CAREERBREW_NOTIFY", "off")
            .env("DO_NOT_TRACK", "1")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(0), "{args:?}{step}: {stderr}");
        String::from_utf8(output.stdout).unwrap()
    };
    // `data status` has its own path check, and `data show` the store's.
    for args in [&["data", "status"][..], &["data", "show", ".plaintext"]] {
        assert_eq!(run(args, "/."), run(args, ""), "{args:?}");
    }
}
