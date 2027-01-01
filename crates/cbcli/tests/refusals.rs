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
                text == "this input is not supported." || text == format!("could not understand the input for {name}. Check the arguments with `careerbrew --help` and retry. Nothing was changed.")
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
        &["day", "plan", "--date", "nope"],
        "The requested day is not",
    ),
    (
        &["day", "update", "s", "--handled", "checkout:a\n"],
        "The --handled value ends",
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

/// A named refusal that needs its own home: files under it (a path that ends
/// with `/` is a folder), the arguments, and a part of the row. `{home}` in
/// an argument is the home's path.
type Case = (
    &'static [(&'static str, &'static str)],
    &'static [&'static str],
    &'static str,
);
const CASES: &[Case] = &[
    (
        &[],
        &["interview", "Ac\u{1}me"],
        "company name holds a control character",
    ),
    (
        &[],
        &["prep", "check", "Ac\u{1}me"],
        "company name holds a control character",
    ),
    (
        &[("answers.json", "[]")],
        &["prep", "check", "Acme", "--answers", "{home}/answers.json"],
        "answers file is not a JSON object",
    ),
    (
        &[],
        &["prep", "check", "stale"],
        "company name stale is reserved",
    ),
    (
        &[(
            "data/work/feed/events.jsonl",
            "{\"id\":\"a\",\"title\":1}\n",
        )],
        &["work", "project", "sync"],
        "printed field that is not text",
    ),
    (
        &[(
            "data/work/feed/events.jsonl",
            "{\"id\":\"a\",\"at\":\"20260105\"}\n",
        )],
        &["work", "project", "sync"],
        "compact or week-form time",
    ),
    (
        &[(
            "careerbrew-plugin.yaml",
            "name: team-plugin\nversion: '1'\n",
        )],
        &["plugin", "add", "{home}"],
        "data folder lies inside the plugin folder",
    ),
    (
        &[(
            "data/source/careerbrew-plugin.yaml",
            "name: team-plugin\nversion: '1'\n",
        )],
        &["plugin", "add", "{home}/data/source"],
        "plugin folder and the data folder overlap",
    ),
    (
        &[("ops/package.json", "{}"), ("ops/.career-ops-data/", "")],
        &["ops", "mode", "de"],
        "marker in the career-ops checkout is a link",
    ),
    (
        &[("data/settings.yaml", "timezone: Nowhere/Town\n")],
        &["ops", "status"],
        "timezone setting is not a known zone",
    ),
    (
        &[],
        &[
            "plugin",
            "new",
            "Acme",
            "--dir",
            "{home}/data/plugin",
            "--no-prompt",
        ],
        "plugin folder is inside the data folder",
    ),
    (
        &[],
        &["work", "session", "handoff", "s", " "],
        "handoff is empty or too long",
    ),
    (
        &[],
        &[
            "work", "session", "handoff", "s", "done", "--link", "ftp://x",
        ],
        "handoff is empty or too long",
    ),
    (
        &[],
        &[
            "day",
            "question",
            "stamp",
            "q",
            "--evidence",
            "https://[nope]/",
        ],
        "malformed bracketed host",
    ),
    (
        &[],
        &[
            "work",
            "agent",
            "event",
            "bot",
            "did a thing",
            "--url",
            "https://[::1]/x",
        ],
        "uses a bracketed IPv6 address",
    ),
    (
        &[],
        &["privacy", "scan", "--file", "{long}"],
        "draft file cannot be opened",
    ),
    (
        &[],
        &["work", "live", "start", "--sources", "~nobody-x/sources.yaml"],
        "names another user's home directory",
    ),
    (
        &[],
        &["work", "feed", "research", "a", "~nobody-x/research.json"],
        "names another user's home directory",
    ),
    (
        &[],
        &["day", "pm-sent", "~nobody-x/sent.txt"],
        "uses another account’s home shorthand",
    ),
    (
        &[],
        &["day", "results", "--date", "20261120"],
        "result date uses a compact or ISO week form",
    ),
    (
        &[(
            "data/work/feed/events.jsonl",
            "{\"id\":\"a\",\"at\":\"2026-01-05T10:00\"}\n{\"id\":\"a\",\"at\":\"2026-01-05T11:00\"}\n",
        ), ("research.json", "[{}]")],
        &["work", "feed", "research", "a", "{home}/research.json"],
        "rows have missing IDs or duplicate IDs",
    ),
    (
        &[
            (
                "data/work/projects.yaml",
                "projects:\n  alpha:\n    sources: []\n    tasks: 5\n",
            ),
            ("data/work/tasks.yaml", "tasks:\n- id: t\n  title: t\n"),
        ],
        &["work", "project", "next", "alpha", "t"],
        "has a non-list tasks field",
    ),
    (
        &[("data/work/live/state.json", "[1]")],
        &["work", "live", "stop"],
        "live worker record cannot be read",
    ),
    (
        &[
            ("data/work/feed/events.jsonl", "{\"at\":\"2026-01-05T10:00\"}\n"),
            ("research.json", "[{}]"),
        ],
        &["work", "feed", "research", "a", "{home}/research.json"],
        "rows have missing IDs or duplicate IDs",
    ),
    (
        &[("rows.json", r#"{"rows": 5}"#)],
        &["work", "standup", "--rows", "rows.json"],
        "The --rows input cannot be used",
    ),
    (
        &[
            ("rows.json", "[{\"title\": \"Order export\"}]"),
            ("bad.json", "[\"a list\"]"),
        ],
        &[
            "work",
            "standup",
            "--rows",
            "rows.json",
            "--proof",
            "bad.json",
        ],
        "A standup note needs repair",
    ),
    (
        &[
            (
                "data/plugins.lock.json",
                r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1","origin":"plugin:example-plugin"}}}"#,
            ),
            (
                "data/plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\nteam_settings: teams.yaml\n",
            ),
            (
                "data/plugins/example-plugin/teams.yaml",
                "team-a: {extra: !!set {a, b}}\n",
            ),
        ],
        &["config", "show"],
        "team settings file uses a YAML form",
    ),
];

/// Refused inputs near a named cause that have another cause, with the part
/// that must not print.
const OTHER_CAUSES: &[Case] = &[
    (
        &[("data/settings.yaml", "- a\n")],
        &["ops", "status"],
        "timezone setting is not a known zone",
    ),
    (
        &[],
        &[
            "work",
            "agent",
            "event",
            "bot",
            "did a thing",
            "--url",
            "https://example.com/r?to=http://[x]",
        ],
        "uses a bracketed IPv6 address",
    ),
    (
        &[(
            "data/work/feed/events.jsonl",
            "{\"id\":\"a\",\"at\":\"2026-02-30T10:00\"}\n",
        )],
        &["work", "project", "sync"],
        "compact or week-form time",
    ),
    (
        &[
            (
                "data/work/feed/events.jsonl",
                "{\"id\":5,\"at\":\"2026-01-05T10:00\"}\n",
            ),
            ("research.json", "[{}]"),
        ],
        &["work", "feed", "research", "a", "{home}/research.json"],
        "rows have missing IDs or duplicate IDs",
    ),
    (
        &[
            (
                "data/work/feed/events.jsonl",
                "{\"id\":null,\"at\":\"2026-01-05T10:00\"}\n",
            ),
            ("research.json", "[{}]"),
        ],
        &["work", "feed", "research", "a", "{home}/research.json"],
        "rows have missing IDs or duplicate IDs",
    ),
    (
        &[],
        &["day", "results", "--date", "nextWeek"],
        "result date uses a compact or ISO week form",
    ),
    (
        &[],
        &["day", "results", "--date", "last-Week"],
        "result date uses a compact or ISO week form",
    ),
    (
        &[],
        &["day", "results", "--date", "2026-W47-12"],
        "result date uses a compact or ISO week form",
    ),
    (
        &[],
        &["day", "results", "--date", "2026W4712"],
        "result date uses a compact or ISO week form",
    ),
];

/// Good inputs near a named cause, with the part that must not print.
const GOOD: &[Case] = &[
    (
        &[],
        &["day", "results", "--date", "2026-01-05"],
        "result date uses a compact or ISO week form",
    ),
    (
        &[("data/work/live/state.json", "{\"cycles\": 2}")],
        &["work", "live", "stop"],
        "live worker record cannot be read",
    ),
    (
        &[
            (
                "data/work/feed/events.jsonl",
                "{\"id\":\"a\",\"at\":\"2026-01-05T10:00\"}\n",
            ),
            ("research.json", "[{}]"),
        ],
        &["work", "feed", "research", "zz", "{home}/research.json"],
        "rows have missing IDs or duplicate IDs",
    ),
    (
        &[(
            "data/work/tasks.yaml",
            "tasks:\n- id: t\n  title: t\n  status: open\n  impact: 3\n  urgency: 3\n",
        )],
        &["work", "plan"],
        "impact or urgency needs a number",
    ),
    (
        &[
            (
                "data/work/projects.yaml",
                "projects:\n  alpha:\n    sources: []\n    tasks: []\n",
            ),
            ("data/work/tasks.yaml", "tasks:\n- id: t\n  title: t\n"),
        ],
        &["work", "project", "next", "alpha", "t"],
        "has a non-list tasks field",
    ),
    (
        &[("draft.txt", "synthetic\n")],
        &["privacy", "scan", "--file", "{home}/draft.txt"],
        "draft file cannot be opened",
    ),
];

/// The exit code and stderr of one case on its own home.
fn run_case(files: &[(&str, &str)], args: &[&str]) -> (Option<i32>, String) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let data = home.join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join(".plaintext"), "").unwrap();
    for (name, body) in files {
        let path = home.join(name);
        if name.ends_with('/') {
            std::fs::create_dir_all(path).unwrap();
            continue;
        }
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
    let at = home.to_str().unwrap();
    // A file name longer than any file system takes.
    let long = "x".repeat(300);
    let output = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(
            args.iter()
                .map(|arg| arg.replace("{home}", at).replace("{long}", &long)),
        )
        .current_dir(&home)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home)
        .env("CAREERBREW_HOME", &data)
        .env("CAREERBREW_KEY_FILE", home.join("backup.key"))
        .env("CAREERBREW_CAREER_OPS_DIR", home.join("ops"))
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOTIFY", "off")
        .env("DO_NOT_TRACK", "1")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn a_named_refusal_on_its_own_home_prints_its_row_alone() {
    let mut wrong = Vec::new();
    for (files, args, part) in CASES {
        let (code, stderr) = run_case(files, args);
        let lines: Vec<&str> = stderr.lines().collect();
        let named = code == Some(64)
            && lines.len() == 3
            && lines[1].starts_with("refused: - ")
            && lines[1].contains(part);
        if !named {
            wrong.push(format!("{args:?} {code:?}: {stderr}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn another_cause_does_not_print_as_the_named_one() {
    for (files, args, part) in OTHER_CAUSES {
        let (code, stderr) = run_case(files, args);
        assert_eq!(code, Some(64), "{args:?}: {stderr}");
        let alone = stderr.lines().count() == 3 && stderr.contains(part);
        assert!(!alone, "{args:?}: {stderr}");
    }
}

#[test]
fn a_good_input_does_not_print_a_named_cause() {
    for (files, args, part) in GOOD {
        let (_, stderr) = run_case(files, args);
        assert!(!stderr.contains(part), "{args:?}: {stderr}");
    }
}

/// Python expands `~<own name>`, so it is not another user's home.
#[test]
fn the_own_account_shorthand_is_not_another_users_home() {
    let (own, _) = careerbrew_vault::keyfile::current_user().unwrap();
    let file = format!("~{own}/synthetic-missing.json");
    for (args, part) in [
        (
            &["work", "live", "start", "--sources", &file][..],
            "names another user's home directory",
        ),
        (
            &["work", "feed", "research", "a", &file],
            "names another user's home directory",
        ),
        (
            &["day", "pm-sent", &file],
            "uses another account’s home shorthand",
        ),
    ] {
        let (code, stderr) = run_case(&[], args);
        let alone = stderr.lines().count() == 3 && stderr.contains(part);
        assert!(!alone, "{code:?} {args:?}: {stderr}");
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
        .chain(text.split("blame::<()>(\"").skip(1))
        .skip(1)
        .filter_map(|rest| rest.split_once('"').map(|(part, _)| part))
        .collect();
    // The manual watcher has its own homes in watch_loop.rs. Several sites
    // can reject the same input, including the four cursor checks.
    let watcher = [
        ("data folder is unavailable", 1),
        ("redaction rules or error text", 1),
        ("Cannot check the inputs for this turn", 6),
        ("Cannot confirm the local date", 4),
        ("Cannot list evidence sources", 1),
        ("Cannot match the program to this checkout", 1),
        ("Cannot use the clock override", 1),
        ("Cannot use the watcher settings", 1),
        ("Cannot use the metrics folder", 1),
        ("Cannot check whether the daily scan is due", 1),
        ("cpu_history field", 1),
        ("Cannot use the source cursors", 4),
        ("Cannot build today's log", 2),
        ("Cannot build today's inbox", 2),
        ("A secret calendar subscription cannot use a proxy", 1),
        ("Unset CAREERBREW_EXTRA_KNOWLEDGE", 2),
        ("data file or folder is a link", 3),
    ];
    // Closed data folder below and the missing plugin digest in refresh_checkouts.
    let mut sites = NAMED.len() + CASES.len() + 2;
    for (part, count) in watcher {
        assert_eq!(
            parts.iter().filter(|&&p| p == part).count(),
            count,
            "{part}"
        );
        assert!(
            careerbrew_web::refusal::named("day.watch", part).is_some(),
            "{part}"
        );
        sites += count;
    }
    assert_eq!(parts.len(), sites, "{parts:?}");
    for part in parts {
        let found = rows.iter().filter(|row| row.contains(part)).count();
        assert_eq!(found, 1, "{part}");
    }
}

#[test]
fn a_manual_turn_prints_only_the_general_check_that_failed() {
    for (reason, part, advice) in [
        ("home", "data folder is unavailable", "The data folder is unavailable, so set CAREERBREW_HOME to an accessible data folder and try again."),
        ("redaction", "redaction rules or error text", "The redaction rules or error text cannot be read safely, so check the configured rules and use a supported text format."),
    ] {
        assert_eq!(
            careerbrew_web::refusal::lines("day.watch", reason, Some(part)),
            format!("refused: this input is not supported.\nrefused: - {advice}\n")
        );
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

#[test]
fn an_unknown_shape_explains_how_to_retry() {
    assert_eq!(careerbrew_web::refusal::lines("synthetic", "route", None),
        "refused: could not understand the input for synthetic. Check the arguments with `careerbrew --help` and retry. Nothing was changed.\n");
}

#[cfg(target_os = "linux")]
#[test]
fn no_top_level_command_starts_the_rehearsal_shim() {
    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Stdio;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let data = careerbrew_vault::test_home::marked(root.join("data"));
    fs::create_dir_all(data.join("work")).unwrap();
    fs::write(data.join(".plaintext"), "").unwrap();
    fs::write(data.join("settings.yaml"), "timezone: UTC\n").unwrap();
    fs::write(
        data.join("work/sources.yaml"),
        "sources: [{kind: sample-unsupported}]\n",
    )
    .unwrap();
    fs::write(root.join("stories"), "").unwrap();
    fs::write(root.join("step"), "runtime").unwrap();
    let calls = root.join("calls");
    let stub = format!(
        "#!/bin/bash\nreport='{}'\ntarget='{}'\nrole=block\n{}",
        root.display(),
        root.join("target").display(),
        include_str!("../../../scripts/no-python-call.sh")
    );
    for name in ["python", "python3", "uv", "uvx"] {
        let path = root.join(name);
        fs::write(&path, &stub).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let python = root.join("python3");
    assert_eq!(
        Command::new("/bin/bash")
            .arg(&python)
            .arg("--version")
            .output()
            .unwrap()
            .status
            .code(),
        Some(127)
    );
    assert!(fs::read_to_string(&calls).unwrap().starts_with("runtime\t"));
    fs::write(&calls, "").unwrap();
    let run = |args: &[&str], input: &[u8]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .args(args)
            .env_clear()
            .current_dir(root)
            .env("PATH", format!("{}:/usr/bin:/bin", root.display()))
            .env("HOME", root)
            .env("CAREERBREW_HOME", &data)
            .env("CAREERBREW_KEY_FILE", root.join("key"))
            .env("CAREERBREW_NATIVE_PYTHON", &python)
            .env(
                "CAREERBREW_NOW",
                if matches!(args, ["start", "--no-watch"] | ["checkup", "--offline"]) {
                    "bad-clock"
                } else {
                    ""
                },
            )
            .env("CAREERBREW_NATIVE_HANDOFF", "1")
            .env("DO_NOT_TRACK", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let answer = child.wait_with_output().unwrap();
        assert_eq!(fs::read_to_string(&calls).unwrap(), "", "{args:?}");
        answer
    };
    let names = include_str!("../../../config/native-routes.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_whitespace().next()?.split('.').next())
        .chain(["update", "start", "checkup", "serve"])
        .collect::<std::collections::BTreeSet<_>>();
    for name in names {
        let out = run(&[name, "--help"], &[]);
        assert!(
            out.status.success() || !out.stderr.is_empty() || !out.stdout.is_empty(),
            "{name}"
        );
    }
    for (args, reason) in [
        (
            &["--no-web", "day", "--bogus", "status"][..],
            "invalid choice",
        ),
        (&["day", "-1.5"][..], "invalid choice"),
        (
            &["data", "--name=syntheticprobe", "set", "profile.yaml"][..],
            "invalid data set arguments",
        ),
    ] {
        let out = run(args, &[]);
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        let message = String::from_utf8(out.stderr).unwrap();
        assert!(message.contains(reason));
        assert!(!message.contains("syntheticprobe") && !message.contains("--python"));
    }
    for (args, input, reason) in [
        (&["start", "--no-watch"][..], &[][..], "refused: "),
        (&["checkup", "--offline"][..], &[][..], "refused: "),
        (
            &["work", "standup", "--rows", "-"][..],
            &[0xff][..],
            "The --rows input cannot be used",
        ),
    ] {
        let out = run(args, input);
        assert_eq!(out.status.code(), Some(64), "{args:?} {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(reason),
            "{args:?} {out:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn retired_launcher_refusals_offer_no_python_rollback() {
    use std::os::unix::ffi::OsStrExt;
    let home = tempfile::tempdir().unwrap();
    let run = |args: &[&std::ffi::OsStr]| {
        Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .env_clear()
            .env("HOME", home.path())
            .env("CAREERBREW_HOME", home.path().join("data"))
            .env("CAREERBREW_FROM_LAUNCHER", "1")
            .args(args)
            .output()
            .unwrap()
    };
    let invalid = std::ffi::OsStr::from_bytes(b"SYNTHCANARY\xff");
    let bad_arg = run(&[invalid]);
    assert!(String::from_utf8_lossy(&bad_arg.stderr).contains("re-enter it using a UTF-8 terminal"));
    let backup = run(&["backup".as_ref(), "create".as_ref(), "--unknown".as_ref()]);
    for out in [bad_arg, backup] {
        assert_eq!(out.status.code(), Some(64));
        assert!(out.stdout.is_empty());
        let error = String::from_utf8(out.stderr).unwrap();
        assert!(error.contains("refused:"));
        assert!(!error.contains("SYNTHCANARY"));
        assert!(!error.contains("--python"));
    }
    assert_eq!(
        run(&["__handovers".as_ref()]).stdout,
        b"Hand-overs: no calls counted in the last 7 days.\n"
    );
    let usage = run(&["SYNTHCANARY".as_ref()]);
    assert_eq!(usage.status.code(), Some(2));
    let error = String::from_utf8(usage.stderr).unwrap();
    assert!(error.contains("invalid choice") && !error.contains("--python"));
    assert_eq!(
        run(&["__handovers".as_ref()]).stdout,
        b"Hand-overs: 100% of 1 calls stayed native in the last 7 days; 0 went to Python.\n"
    );
}

/// #3158: an agent sandbox can read the data folder but not write to it. The
/// day commands then name that cause and the fix, not a list of other causes.
#[test]
fn a_day_command_names_a_data_folder_it_cannot_write() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &std::path::Path, bits| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(bits)).unwrap();
    };
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(data.join("day")).unwrap();
    std::fs::write(data.join(".plaintext"), "").unwrap();
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .args(args)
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
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (
            output.status.code(),
            text(output.stdout),
            text(output.stderr),
        )
    };
    let day = data.join("day");
    let lock = data.join(".update.lock");
    std::fs::write(&lock, "").unwrap();
    let left = || {
        [&data, &day].into_iter().any(|folder| {
            let mut entries = std::fs::read_dir(folder).unwrap().flatten();
            entries.any(|entry| {
                let name = entry.file_name();
                name.to_string_lossy().starts_with(".write-check")
            })
        })
    };
    let cause = "cannot write to its data folder";
    let start = ["day", "start", "--update-only", "--json"];
    // careerbrew opens the top folder again at each start, which a sandbox
    // refuses. So close what each command writes: `day` and the update lock.
    mode(&lock, 0o400);
    mode(&day, 0o500);
    let plan = run(&["day", "run", "--json"]);
    let update = run(&start);
    mode(&day, 0o700);
    // `day run` already stopped with exit 2: only its text changes.
    assert_eq!(plan.0, Some(2), "{plan:?}");
    assert!(plan.1.contains(cause), "{plan:?}");
    // `day start` is a refusal, so it keeps exit 64 and names one cause.
    assert_eq!(update.0, Some(64), "{update:?}");
    assert!(update.2.contains(cause), "{update:?}");
    assert!(!update.2.contains("possible causes"), "{update:?}");
    // Both folders take a write and the same command fails for another cause:
    // the list stays, and the check leaves no file.
    let other = run(&start);
    assert_eq!(other.0, Some(64), "{other:?}");
    assert!(other.2.contains("possible causes"), "{other:?}");
    assert!(!other.2.contains(cause), "{other:?}");
    assert!(!left());
    // The folder opens again, so the plan works.
    mode(&lock, 0o600);
    let open = run(&["day", "run", "--json"]);
    assert_eq!(open.0, Some(0), "{open:?}");
}
