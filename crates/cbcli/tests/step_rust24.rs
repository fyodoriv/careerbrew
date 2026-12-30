// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! rust-24 native handlers: parity with the Python CLI in synthetic homes
//! for "time.baseline", "checklist", "work.project.list",
//! "work.project.rules", "work.project.rules-set", "work.project.remove",
//! "work.project.archive", "work.project.unarchive", "work.project.quiz",
//! "work.project.gate", "work.project.update", "work.project.source",
//! "work.project.check", "work.project.prd", "work.project.next",
//! "work.project.reference", "work.project.memory", "work.project.set",
//! "work.project.explain", "metrics.time-saved", "cards.publish",
//! "work.project.add", "work.project.show", "work.project.sync",
//! "drill.progress", "signals", "telemetry.status", "telemetry.on" and
//! "indie.review".
//!
//! Python's answers are recorded (#2247): only the recorder starts Python.
//! The web version token cannot be recorded; it is in `step_rust24_live.rs`.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;

use common::*;
use oracle::{assert_same, compare, compare_live, replay_case, require_refusal};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use terminal::assert_same_tty;

/// One clock for every test in this binary (the variable is process-wide).
const NOW: &str = "2026-11-20T09:00:00";

const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");
const ODD_PROFILE: (&str, &str) = ("profile.yaml", "- one\n- two\n");

/// Two plain projects (one with standing rules) and one prep project.
const PROJECTS: &[&[&str]] = &[
    &["work", "project", "add", "alpha"],
    &[
        "work",
        "project",
        "add",
        "beta",
        "--title",
        "Synthetic beta",
    ],
    &["work", "project", "add", "prepper", "--kind", "prep"],
    &[
        "work",
        "project",
        "rules-set",
        "alpha",
        "--text",
        "Synthetic standing rule",
        "--yes",
    ],
];

/// The frozen console runs in another tree. A home that names the built
/// checkout lets it hand `checklist` and `day inbox` to the native program.
fn with_checkout(mut home: Home) -> Home {
    native_checkout(&mut home);
    home
}

fn checkout_home(setup: &Setup) -> Home {
    with_checkout(prepare_setup(setup))
}

fn same(home: &Home, args: &[&str], label: &str) {
    assert_same(home, args, true, label);
}

/// Intentional difference from the recorded Python (#125): `set` also names
/// the quiet date it saved.
fn same_but_quiet_date(home: &Home, args: &[&str], label: &str) {
    let case = replay_case(home, args, label);
    let mut seen = observe(home, args, &Side::Native);
    let tail = format!(", quiet until {}", args.last().unwrap());
    assert!(seen.stdout.contains(&tail), "{label}: {}", seen.stdout);
    seen.stdout = seen.stdout.replace(&tail, "");
    compare(&case, &seen, true, label);
}

fn refused(home: &Home, args: &[&str], label: &str) {
    require_refusal(home, args, label);
}

/// A recorded home. Both checkouts are `<repo>`: the recorder runs Python from
/// the pinned tree. Setup commands give new projects random ids: fix them.
fn prepare_setup(setup: &Setup) -> Home {
    let mut home = oracle::prepare_setup(setup);
    let built = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    for checkout in [repo(), built] {
        home.aliases
            .push((checkout.display().to_string(), "<repo>"));
    }
    if !setup.cli.is_empty() {
        fix_ids(&home);
    }
    home
}

/// Replaces the random project ids that the setup commands wrote.
fn fix_ids(home: &Home) {
    let keys =
        |create| careerbrew_vault::synthetic::key_for_data(&home.data, home.key.as_ref(), create);
    let store = careerbrew_vault::store::Store::new(&home.data, true, &keys);
    let path = home.data.join("work/projects.yaml");
    let Ok(raw) = std::fs::read(&path) else {
        return;
    };
    let sealed = raw.starts_with(careerbrew_vault::MAGIC) || raw.starts_with(b"gAAAAA");
    let text = if sealed {
        store.read_text(&path, None, false).unwrap().unwrap()
    } else {
        String::from_utf8(raw).unwrap()
    };
    let fixed = with_fixed_ids(&text);
    if fixed == text {
        return;
    }
    if sealed {
        store.write_text(&path, &fixed).unwrap();
    } else {
        std::fs::write(&path, fixed).unwrap();
    }
    keep(home);
}

/// Each 32-digit id becomes a fixed one, in the order they appear.
fn with_fixed_ids(text: &str) -> String {
    let mut ids: Vec<String> = Vec::new();
    let mut out = String::new();
    let mut run = String::new();
    for c in text.chars().chain(['\0']) {
        if c.is_ascii_hexdigit() {
            run.push(c);
            continue;
        }
        if run.len() == 32 {
            let number = ids.iter().position(|id| *id == run).unwrap_or_else(|| {
                ids.push(run.clone());
                ids.len() - 1
            });
            // UUID version 4 form. It holds letters, so YAML reads text.
            let letter = char::from(b"abcdef"[number % 6]).to_string();
            out.push_str(&format!(
                "{}4{}8{}",
                letter.repeat(12),
                letter.repeat(3),
                letter.repeat(15)
            ));
        } else {
            out.push_str(&run);
        }
        run.clear();
        if c != '\0' {
            out.push(c);
        }
    }
    out
}

/// Runs `run` for Python when recording and for the binary always: the same
/// value. `run` must not call the recorder itself.
fn as_python(home: &Home, args: &[&str], run: impl Fn(&Side) -> Value) -> Value {
    let key = oracle::next_case();
    let want = oracle::answer(&key, oracle::start(home, args), || run(&Side::Python));
    assert_eq!(run(&Side::Native), want, "{args:?}");
    want
}

/// `as_python` whose recording also holds the console script to the value.
fn as_python_and_console(home: &Home, args: &[&str], run: impl Fn(&Side) -> Value) -> Value {
    as_python(home, args, |side| {
        let got = run(side);
        if matches!(side, Side::Python) {
            assert_eq!(run(&Side::Console), got, "{args:?}: console");
        }
        got
    })
}

/// The binary, and the `recorded` side too while the recorder runs: for
/// checks of fixed facts, which need no saved answer.
fn binary_and_when_recording(recorded: Side) -> Vec<Side> {
    let mut sides = vec![Side::Native];
    if oracle::recording() {
        sides.push(recorded);
    }
    sides
}

/// Installs synthetic plugins. The recording keeps the lock that Python
/// writes; both runs then start from that lock and copies of the sources.
fn install_plugins(home: &Home, sources: &[PathBuf]) {
    let roots = [
        (repo().display().to_string(), "<repo>"),
        (home.home.display().to_string(), "<home>"),
    ];
    let lock = home.data.join("plugins.lock.json");
    let keys =
        |create| careerbrew_vault::synthetic::key_for_data(&home.data, home.key.as_ref(), create);
    let store = careerbrew_vault::store::Store::new(&home.data, true, &keys);
    let shown: Vec<_> = sources
        .iter()
        .map(|source| portable(source.display().to_string(), &roots))
        .collect();
    let key = oracle::next_case();
    let inputs = json!([oracle::start(home, &["plugin", "add"]), shown]);
    let saved = oracle::answer(&key, inputs, || {
        for source in sources {
            let done = python(home, &["plugin", "add", source.to_str().unwrap()])
                .env("CAREERBREW_NATIVE", "off")
                .output()
                .unwrap();
            assert!(done.status.success(), "{done:?}");
        }
        let text = store.read_text(&lock, None, false).unwrap().unwrap();
        restore(home);
        json!(portable(text, &roots))
    });
    let mut text = saved.as_str().unwrap().to_owned();
    for (value, label) in &roots {
        text = text.replace(label, value);
    }
    let installed: Value = serde_json::from_str(&text).unwrap();
    let dir = home.data.join("plugins");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, entry) in installed["plugins"].as_object().unwrap() {
        let source = entry["local_path"].as_str().unwrap();
        copy_tree(Path::new(source), &dir.join(name));
    }
    store.write_text(&lock, &text).unwrap();
    keep(home);
}

fn empty_home(id: &'static str) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[ZONE],
    })
}

fn projects_home(id: &'static str) -> Home {
    prepare_setup(&Setup {
        id,
        cli: PROJECTS,
        files: &[ZONE],
    })
}

/// A profile that is not a map stops Python's `say`: the native side must
/// refuse, and the console script then gives Python's result. The profile is
/// planted after the setup commands, which print with `say`.
fn redact_home(id: &'static str) -> Home {
    let home = projects_home(id);
    plant(&home, ODD_PROFILE.0, ODD_PROFILE.1);
    home
}

#[test]
fn time_baseline_matches_python() {
    strict(NOW);
    // No timezone setting here: `Etc/UTC` is outside the YAML subset the
    // settings writer serves, so such a home goes to Python.
    let home = prepare_setup(&Setup {
        id: "time-plain",
        cli: &[],
        files: &[PLAIN],
    });
    for (args, label) in [
        (
            ["time", "baseline", "pm_update", "12"],
            "time.baseline measured",
        ),
        (
            ["time", "baseline", "standup", "0"],
            "time.baseline back to estimate",
        ),
        (
            ["time", "baseline", "inbox", "abc"],
            "time.baseline not a number",
        ),
        (
            ["time", "baseline", "day_log", "601"],
            "time.baseline out of range",
        ),
        (
            ["time", "baseline", "evidence", "7.5"],
            "time.baseline fraction",
        ),
        (
            ["time", "baseline", "pm_update", "١٢"],
            "time.baseline digits outside ASCII",
        ),
        (
            ["time", "baseline", "pm_update", "７００"],
            "time.baseline digits out of range",
        ),
    ] {
        same(&home, &args, label);
    }
    let set = prepare_setup(&Setup {
        id: "time-set",
        cli: &[&["config", "set", "work_start", "08:30"]],
        files: &[PLAIN],
    });
    same(
        &set,
        &["time", "baseline", "promo_doc", "90"],
        "time.baseline keeps other settings",
    );
    let encrypted = prepare_setup(&Setup {
        id: "time-encrypted",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[],
    });
    same(
        &encrypted,
        &["time", "baseline", "pm_update", "12"],
        "time.baseline sealed settings",
    );
    // A value error writes nothing, so it is served even when sealed.
    same(
        &encrypted,
        &["time", "baseline", "pm_update", "abc"],
        "time.baseline error in a sealed home",
    );
    same(
        &empty_home("time-zone"),
        &["time", "baseline", "pm_update", "12"],
        "time.baseline with a time zone",
    );
    refused(
        &redact_home("time-redact"),
        &["time", "baseline", "pm_update", "12"],
        "time.baseline redaction input",
    );
}

#[test]
fn checklist_matches_python() {
    strict(NOW);
    same(
        &with_checkout(empty_home("checklist-empty")),
        &["checklist"],
        "checklist fresh",
    );
    let set = checkout_home(&Setup {
        id: "checklist-pm",
        cli: &[],
        files: &[(
            "settings.yaml",
            "timezone: Etc/UTC\npm_slack: '#synthetic'\nfirst_run_checklist: false\n",
        )],
    });
    same(&set, &["checklist"], "checklist pm set and hidden");
    let goals = checkout_home(&Setup {
        id: "checklist-goal",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("goals.yaml", "queue: [{title: Synthetic goal}]\n"),
        ],
    });
    same(&goals, &["checklist"], "checklist with a goals file");
    // Every step done: the list is shown as done and the hide line goes.
    let all = checkout_home(&Setup {
        id: "checklist-all",
        cli: &[],
        files: &[
            (
                "settings.yaml",
                "timezone: Etc/UTC\npm_email: synthetic@example.com\n",
            ),
            PLAIN,
            (
                "work/sources.yaml",
                "sources:\n- kind: git\n  path: /synthetic/repo\n",
            ),
            ("day/watch.json", "{\"state\": \"paused\", \"version\": 2}"),
            ("work/tasks.yaml", "tasks:\n- id: t001\n  title: Synthetic task\n"),
            ("goals.yaml", "long_term:\n- text: Synthetic long goal\n"),
            (
                "day/inbox.json",
                "{\"items\": [{\"id\": \"i1\", \"status\": \"new\"}, {\"id\": \"i2\", \"status\": \"accepted\"}]}",
            ),
        ],
    });
    same(&all, &["checklist"], "checklist every step done");
    // Some files exist but mark nothing done; a legacy upcoming goal counts.
    let partial = checkout_home(&Setup {
        id: "checklist-partial",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("work/connectors.yaml", "connectors: []\n"),
            ("day/watch.json", "{\"state\": \"off\"}"),
            ("work/tasks.yaml", "tasks: []\n"),
            (
                "goals.yaml",
                "upcoming:\n  title: Synthetic old goal\n  date: '2026-10-01'\n",
            ),
            (
                "day/inbox.json",
                "{\"items\": [{\"id\": \"i1\", \"status\": \"new\"}]}",
            ),
        ],
    });
    same(&partial, &["checklist"], "checklist partly done");
    // Shapes the shared view leaves to Python: a goal date YAML reads as a
    // date (Python compares it with text and raises), and a task in the old
    // one-`link` form (`priorities._migrate` rewrites it).
    let dated = checkout_home(&Setup {
        id: "checklist-yaml-date",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "goals.yaml",
                "queue:\n- title: Synthetic goal\n  date: 2026-12-01\n",
            ),
        ],
    });
    refused(&dated, &["checklist"], "checklist goal with a YAML date");
    let legacy = checkout_home(&Setup {
        id: "checklist-legacy-link",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  link: https://example.com/t\n  title: Synthetic task\n",
            ),
        ],
    });
    refused(&legacy, &["checklist"], "checklist task with a legacy link");
}

// Intentional difference: a privacy term cannot replace JSON syntax.
#[test]
fn project_json_redacts_values_only() {
    strict(NOW);
    let home = projects_home("list-projects");
    plant(&home, "profile.yaml", "sensitive: ['Null', Name, Alpha]\n");
    let result = observe(&home, &["work", "project", "list", "--json"], &Side::Native);
    assert_eq!(result.code, Some(0));
    let value: Value = serde_json::from_str(&result.stdout).unwrap();
    assert!(value["projects"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["name"] == "[REDACTED]" && row.get("latest_update") == Some(&Value::Null)));
    assert!(!result.stdout.contains("alpha"));
}

#[test]
fn work_project_list_matches_python() {
    strict(NOW);
    let empty = empty_home("list-empty");
    same(
        &empty,
        &["work", "project", "list"],
        "work.project.list empty",
    );
    same(
        &empty,
        &["work", "project", "list", "--all"],
        "work.project.list empty all",
    );
    same(
        &empty,
        &["work", "project", "list", "--json"],
        "work.project.list empty json",
    );
    for status in ["active", "inactive", "all"] {
        same(
            &empty,
            &["work", "project", "list", "--status", status],
            "work.project.list empty status",
        );
        same(
            &empty,
            &["work", "project", "list", "--status", status, "--json"],
            "work.project.list empty status json",
        );
    }
    let with_projects = projects_home("list-projects");
    same(
        &with_projects,
        &["work", "project", "list"],
        "work.project.list with projects",
    );
    same(
        &with_projects,
        &["work", "project", "list", "--status", "inactive"],
        "work.project.list inactive with projects",
    );
}

#[test]
fn work_project_rules_matches_python() {
    strict(NOW);
    let home = projects_home("rules");
    same(
        &home,
        &["work", "project", "rules", "alpha"],
        "work.project.rules hidden",
    );
    same(
        &home,
        &["work", "project", "rules", "alpha", "--json"],
        "work.project.rules hidden json",
    );
    for args in [
        &["work", "project", "rules", "alpha"][..],
        &["work", "project", "rules", "alpha", "--json"],
    ] {
        assert_same_tty(&home, args, "owner reads standing rules");
    }
    same(
        &home,
        &["work", "project", "rules", "beta"],
        "work.project.rules none",
    );
    same(
        &home,
        &["work", "project", "rules", "beta", "--json"],
        "work.project.rules none json",
    );
    same(
        &home,
        &["work", "project", "rules", "nope"],
        "work.project.rules unknown",
    );
    same(
        &empty_home("rules-empty"),
        &["work", "project", "rules", "nope"],
        "work.project.rules no projects",
    );
    refused(
        &redact_home("rules-redact"),
        &["work", "project", "rules", "beta"],
        "work.project.rules redaction input",
    );
}

#[test]
fn shared_rules_must_stay_with_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "rules-alias",
        cli: &[],
        files: &[
            PLAIN,
            ZONE,
            (
                "work/projects.yaml",
                "projects: {alpha: &entry {standing_rules: Prior}, beta: *entry}\n",
            ),
        ],
    });
    assert_refused_unwritten(
        &home,
        &[
            "work",
            "project",
            "rules-set",
            "alpha",
            "--text",
            "Updated",
            "--yes",
        ],
        "shared project",
    );
}

#[test]
fn project_editor_rejects_a_stale_save() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "project-editor-race",
        cli: &[],
        files: &[PLAIN, ("work/projects.yaml", "projects: {alpha: {}}\n")],
    });
    let script = home._dir.path().join("editor.sh");
    with_env(
        &mut home,
        "EDITOR",
        &format!("/bin/sh '{}'", script.display()),
    );
    let args = ["data", "edit", "work/projects.yaml"];
    let edit = |side: &Side| match side {
        Side::Native => native_terminal(&home, &args),
        _ => observe_tty(&home, &args, side),
    };
    let mut sides = binary_and_when_recording(Side::Python);
    sides.extend(binary_and_when_recording(Side::Console).into_iter().skip(1));
    for side in sides {
        // Interleave a second complete replacement while the first editor is open.
        std::fs::write(
            &script,
            r#"set -eu
printf 'projects: {beta: {}}\n' > "$CAREERBREW_HOME/work/other"
/bin/mv "$CAREERBREW_HOME/work/other" "$CAREERBREW_HOME/work/projects.yaml"
printf 'projects: {gamma: {}}\n' > "$1"
"#,
        )
        .unwrap();
        let stale = edit(&side);
        assert_eq!(stale.code, Some(1), "{stale:?}");
        assert!(stale.stdout.contains("projects changed"));
        let file = home.data.join("work/projects.yaml");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "projects: {beta: {}}\n"
        );
        assert!(home.data.join("work/.projects.yaml.lock").is_file());
        assert_eq!(
            std::fs::read_dir(home.data.join(".edit")).unwrap().count(),
            0
        );

        std::fs::write(&script, "printf 'projects: {gamma: {}}\\n' > \"$1\"\n").unwrap();
        let fresh = edit(&side);
        assert_eq!(fresh.code, Some(0), "{fresh:?}");
        assert_eq!(
            std::fs::read_to_string(file).unwrap(),
            "projects: {gamma: {}}\n"
        );
    }
}

#[test]
fn an_empty_project_lock_alone_does_not_advance_the_web_version() {
    use careerbrew_web::version::{files_version, CHANGE_DIRS};
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "project-lock-version",
        cli: &[],
        files: &[PLAIN, ("work/projects.yaml", "projects: {alpha: {}}\n")],
    });
    let version = || files_version(&home.data, CHANGE_DIRS);
    let lock = home.data.join("work/.projects.yaml.lock");
    let before = version();
    std::fs::write(&lock, "").unwrap();
    assert_eq!(version(), before);
    std::fs::write(home.data.join("work/projects.yaml"), "projects: {}\n").unwrap();
    let after = version();
    assert_ne!(after, before);
    std::fs::write(lock, "unexpected content").unwrap();
    assert_ne!(version(), after);
}

#[test]
fn a_read_only_project_save_reports_permission_denied() {
    use std::os::unix::fs::PermissionsExt;
    strict(NOW);
    const PROJECTS: &str = "projects:\n  alpha:\n    standing_rules: Prior\n";
    let home = prepare_setup(&Setup {
        id: "project-read-only",
        cli: &[],
        files: &[
            PLAIN,
            ("work/projects.yaml", PROJECTS),
            ("work/.projects.yaml.lock", ""),
        ],
    });
    let work = home.data.join("work");
    for value in ["New", "Prior"] {
        let args = [
            "work",
            "project",
            "rules-set",
            "alpha",
            "--yes",
            "--text",
            value,
        ];
        for side in binary_and_when_recording(Side::Python) {
            restore(&home);
            std::fs::set_permissions(&work, std::fs::Permissions::from_mode(0o555)).unwrap();
            let seen = observe_current(&home, &args, &side);
            std::fs::set_permissions(&work, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(seen.code, Some(2), "{seen:?}");
            assert!(
                seen.events
                    .iter()
                    .any(|row| row.contains("cli.error") && row.contains("permissionerror")),
                "{seen:?}"
            );
            assert_eq!(
                std::fs::read_to_string(work.join("projects.yaml")).unwrap(),
                PROJECTS
            );
        }
    }
}

#[test]
fn confirmed_rules_only_change_the_named_project() {
    strict(NOW);
    const FILE: &str = "work/projects.yaml";
    const FIRST: &str = "projects:\n  alpha: {}\n  beta: {standing_rules: Other}\n";
    const NEXT: &str =
        "projects:\n  alpha: {standing_rules: Prior}\n  beta: {standing_rules: Other}\n";
    let h = prepare_setup(&Setup {
        id: "write-standing-rules",
        cli: &[],
        files: &[PLAIN, (FILE, FIRST)],
    });
    let limit = "x".repeat(1000);
    // Twice as many bytes as characters: the limit counts characters.
    let accented = "é".repeat(1000);
    for (before, value, expected) in [
        (
            FIRST,
            Some("\u{a0}Règle — café 🚀\u{3000}"),
            "Règle — café 🚀",
        ),
        (NEXT, Some(accented.as_str()), accented.as_str()),
        (FIRST, Some("Synthetic rule"), "Synthetic rule"),
        (NEXT, Some("  New  instruction  "), "New  instruction"),
        (NEXT, None, ""),
        (NEXT, Some(limit.as_str()), limit.as_str()),
    ] {
        plant(&h, FILE, before);
        let mut args = vec!["work", "project", "rules-set", "alpha", "--yes"];
        match value {
            Some(text) => args.extend(["--text", text]),
            None => args.push("--clear"),
        }
        let (seen, _) = compare_live(&h, &args, true, "standing rules");
        assert_eq!(seen.code, Some(0));
        assert_eq!(seen.stdout, "standing rules saved\n");
        assert!(seen
            .events
            .iter()
            .any(|line| line.contains("work.project") && line.contains("rules")));
        for secret in [expected, "Other", "Prior"] {
            if !secret.is_empty() {
                assert!(!seen.events.iter().any(|line| line.contains(secret)));
            }
        }
        let yaml = std::fs::read_to_string(h.data.join(FILE)).unwrap();
        let saved = careerbrew_setup::value::from_canon(
            &careerbrew_vault::json_yaml::yaml_read(&yaml).unwrap(),
        );
        assert_eq!(saved["projects"]["alpha"]["standing_rules"], expected);
        assert_eq!(saved["projects"]["beta"]["standing_rules"], "Other");
    }
    for text in ["multiple\nlines", "two\u{2028}lines", "one\tline"] {
        let args = [
            "work",
            "project",
            "rules-set",
            "alpha",
            "--yes",
            "--text",
            text,
        ];
        assert_refused_unwritten(&h, &args, "unsupported text");
        refused(&h, &args, "unsupported text");
    }
}

#[test]
fn removal_defers_a_team_priority_before_taking_the_lock() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "remove-team-priority",
        cli: &[],
        files: &[
            PLAIN, ZONE,
            ("work/projects.yaml", "projects:\n  alpha: {}\n  beta: {}\n"),
            ("plugins.lock.json", r#"{"plugins":{"demo":{"name":"demo","version":"1"}}}"#),
            ("plugins/demo/careerbrew-plugin.yaml", "name: demo\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults: {project_priority: [alpha]}\n"),
            ("plugins/demo/teams.yaml", "team-a: {}\n"),
        ],
    });
    let args = ["work", "project", "remove", "alpha", "--yes"];
    assert_refused_unwritten(&home, &args, "priority from team settings");
    // The same plugin with a local value must get past the guard.
    plant(&home, "settings.yaml", "project_priority: [alpha]\n");
    let local = observe(&home, &args, &Side::Native);
    assert_eq!(local.code, Some(0), "{local:?}");
    assert!(local.stdout.contains("still ranked"), "{local:?}");
}

#[test]
fn removal_keeps_the_notes_tasks_and_priority_entry() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "remove-ranked",
        cli: &[],
        files: &[
            PLAIN,
            ("settings.yaml", "project_priority: [alpha=aa*|bb*, beta]\n"),
            (
                "work/projects.yaml",
                "projects:\n  alpha:\n    memory: work/notes.md\n  beta: {}\n",
            ),
            ("work/notes.md", "# Synthetic notes\n"),
            ("work/tasks.yaml", "tasks: [{id: t001, project: alpha}]\n"),
        ],
    });
    let args = ["work", "project", "remove", "alpha", "--yes"];
    let (out, _) = compare_live(&h, &args, true, "confirmed removal");
    assert_eq!(out.code, Some(0));
    assert_eq!(out.stdout,"alpha removed; its memory file stays: work/notes.md (it is still ranked: careerbrew work priority remove alpha)\n");
    assert!(out
        .events
        .iter()
        .any(|row| row.contains("work.project") && row.contains("remove")));
    let read = |file: &str| std::fs::read_to_string(h.data.join(file)).unwrap();
    assert_eq!(read("work/projects.yaml"), "projects:\n  beta: {}\n");
    assert_eq!(read("work/notes.md"), "# Synthetic notes\n");
    assert_eq!(
        read("work/tasks.yaml"),
        "tasks: [{id: t001, project: alpha}]\n"
    );
    assert_eq!(
        read("settings.yaml"),
        "project_priority: [alpha=aa*|bb*, beta]\n"
    );
}

#[test]
fn removal_names_each_referrer_once_and_refuses_uncertain_records() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "remove-used",
        cli: &[],
        files: &[PLAIN],
    });
    let args = ["work", "project", "remove", "alpha", "--yes"];
    let path = "work/projects.yaml";
    let linked = "projects:\n  alpha: {}\n  zeta: {parent: alpha, links: [alpha]}\n  gamma: {links: [alpha]}\n  beta: {parent: alpha}\n";
    plant(&h, path, linked);
    let (out, _) = compare_live(&h, &args, true, "referring projects");
    assert_eq!(out.code, Some(2));
    assert!(out
        .stdout
        .contains("beta, gamma, zeta name alpha as a parent or link"));
    assert_eq!(std::fs::read_to_string(h.data.join(path)).unwrap(), linked);
    plant(
        &h,
        path,
        "projects: {alpha: {}, beta: {links: &links [gamma]}, gamma: {}, delta: {links: *links}}\n",
    );
    assert_refused_unwritten(&h, &args, "shared links on surviving projects");
    for (file, contents) in [
        (path, "projects: {alpha: {}, beta: {links: alpha}}\n"),
        (path, "projects: {alpha: {memory: [bad]}}\n"),
        ("settings.yaml", "project_priority: [42]\n"),
    ] {
        plant(&h, path, "projects: {alpha: {}}\n");
        plant(&h, file, contents);
        assert_refused_unwritten(&h, &args, file);
        refused(&h, &args, file);
    }
}

#[test]
fn work_project_rules_set_matches_python() {
    strict(NOW);
    let home = projects_home("rules-set");
    let long = "x".repeat(1001);
    for (args, label) in [
        (
            vec![
                "work",
                "project",
                "rules-set",
                "alpha",
                "--text",
                "New rule",
            ],
            "work.project.rules-set without yes",
        ),
        (
            vec!["work", "project", "rules-set", "alpha", "--clear"],
            "work.project.rules-set clear without yes",
        ),
        (
            vec!["work", "project", "rules-set", "nope", "--clear", "--yes"],
            "work.project.rules-set unknown",
        ),
        (
            vec![
                "work",
                "project",
                "rules-set",
                "alpha",
                "--text",
                long.as_str(),
                "--yes",
            ],
            "work.project.rules-set too long",
        ),
    ] {
        same(&home, &args, label);
    }
    same(
        &home,
        &[
            "work",
            "project",
            "rules-set",
            "alpha",
            "--text",
            "New rule",
            "--yes",
        ],
        "work.project.rules-set real write",
    );
    same(
        &home,
        &[
            "work",
            "project",
            "rules-set",
            "alpha",
            "--text",
            "x",
            "--clear",
        ],
        "work.project.rules-set text and clear",
    );
}

#[test]
fn archive_keeps_the_first_date_and_unarchive_restores_watching() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "archive-dates",
        cli: &[],
        files: &[ZONE, PLAIN, (
            "work/projects.yaml",
            "projects:\n  alpha:\n    archived_at: '2026-10-01T08:00:00+00:00'\n    status_reason: Earlier reason\n    title: Saved title\n",
        )],
    });
    for action in ["archive", "unarchive"] {
        let args = ["work", "project", action, "alpha"];
        same(&home, &args, action);
        let result = observe(&home, &args, &Side::Native);
        assert_eq!(result.code, Some(0));
        let yaml = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
        let saved = careerbrew_setup::value::yaml_read(&yaml).unwrap();
        let project = &saved["projects"]["alpha"];
        assert_eq!(project["title"], "Saved title");
        if action == "archive" {
            assert_eq!(project["archived_at"], "2026-10-01T08:00:00+00:00");
            assert_eq!(project["status_since"], "2026-10-01");
            assert_eq!(project["status_reason"], "archived");
            assert_eq!(project["status"], "inactive");
        } else {
            assert!(project.get("archived_at").is_none());
            assert_eq!(project["status_since"], "2026-11-20");
            assert_eq!(project["status_reason"], "");
            assert_eq!(project["status"], "active");
        }
    }
}

#[test]
fn work_project_remove_and_archive_match_python() {
    strict(NOW);
    let home = projects_home("remove");
    same(
        &home,
        &["work", "project", "remove", "alpha"],
        "work.project.remove without yes",
    );
    same(
        &home,
        &["work", "project", "remove", "nope", "--yes"],
        "work.project.remove unknown",
    );
    same(
        &home,
        &["work", "project", "remove", "beta", "--yes"],
        "work.project.remove real delete",
    );
    same(
        &home,
        &["work", "project", "archive", "prepper"],
        "open prep gates stay with Python",
    );
    same(
        &home,
        &["work", "project", "archive", "nope"],
        "work.project.archive unknown",
    );
    same(
        &home,
        &["work", "project", "archive", "beta"],
        "work.project.archive real write",
    );
    same(
        &home,
        &["work", "project", "unarchive", "nope"],
        "work.project.unarchive unknown",
    );
    same(
        &empty_home("archive-empty"),
        &["work", "project", "unarchive", "nope"],
        "work.project.unarchive no projects",
    );
    same(
        &home,
        &["work", "project", "unarchive", "beta"],
        "work.project.unarchive real write",
    );
}

#[test]
fn work_project_quiz_and_gate_match_python() {
    strict(NOW);
    let home = projects_home("prep");
    let quiz = |name: &'static str| {
        [
            "work", "project", "quiz", name, "--asked", "3", "--missed", "1",
        ]
    };
    same(&home, &quiz("nope"), "work.project.quiz unknown");
    same(&home, &quiz("alpha"), "work.project.quiz not prep");
    same(&home, &quiz("prepper"), "work.project.quiz real write");
    same(
        &home,
        &["work", "project", "gate", "nope", "tool"],
        "work.project.gate unknown",
    );
    same(
        &home,
        &["work", "project", "gate", "beta", "questions"],
        "work.project.gate not prep",
    );
    same(
        &home,
        &["work", "project", "gate", "prepper", "tool"],
        "work.project.gate real write",
    );
    let linked = shown_home(
        "prep-existing-marks",
        "projects:\n  prepper:\n    kind: prep\n    event_on: '2026-12-31'\n    sources: [{kind: doc, ref: notes.md}]\n    gates: {tool: '2026-11-18T12:00:00+00:00'}\n    quizzes: [{at: '2026-11-18T12:00:00+00:00', asked: 2, missed: 1}]\n",
    );
    same(
        &linked,
        &quiz("prepper"),
        "requiz a prep project with saved sources",
    );
    same(
        &linked,
        &["work", "project", "gate", "prepper", "links", "notes.md"],
        "mark a saved prep source read",
    );
}

#[test]
fn project_writers_keep_another_projects_changes() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "project-writers",
        cli: &[],
        files: &[PLAIN, ("work/.projects.yaml.lock", ""), ("work/projects.yaml",
            "projects:\n  alpha:\n    sources: [{kind: doc, ref: doc-9}]\n  beta:\n    updates: [{kind: project, text: separate edit}]\n")],
    });
    same(
        &home,
        &[
            "work",
            "project",
            "update",
            "alpha",
            "project",
            "update from alpha",
        ],
        "US-77 append",
    );
    same(
        &home,
        &[
            "work",
            "project",
            "check",
            "alpha",
            "doc-9",
            "--status",
            "seen by alpha",
        ],
        "US-77 check",
    );
}

#[test]
fn work_project_update_source_check_and_prd_match_python() {
    strict(NOW);
    let home = projects_home("update");
    let long = "y".repeat(201);
    for (args, label) in [
        (
            vec!["work", "project", "update", "alpha", "weather", "Synthetic"],
            "work.project.update bad kind",
        ),
        (
            vec!["work", "project", "update", "alpha", "team", "   "],
            "work.project.update empty text",
        ),
        (
            vec!["work", "project", "update", "alpha", "team", long.as_str()],
            "work.project.update long text",
        ),
        (
            vec!["work", "project", "update", "nope", "team", "Synthetic"],
            "work.project.update unknown",
        ),
        (
            vec![
                "work",
                "project",
                "source",
                "alpha",
                "wiki",
                "synthetic-ref",
            ],
            "work.project.source bad kind",
        ),
        (
            vec![
                "work",
                "project",
                "check",
                "alpha",
                "--since",
                "--status",
                "Synthetic",
            ],
            "work.project.check since with status",
        ),
        (
            vec!["work", "project", "prd", "alpha", "--slot", "600"],
            "work.project.prd slot too big",
        ),
        (
            vec!["work", "project", "prd", "alpha", "--slot", "0"],
            "work.project.prd slot zero",
        ),
        (
            vec!["work", "project", "prd", "alpha", "--slot", "520.5"],
            "work.project.prd slot fraction",
        ),
        // #452: a source add with a known kind is served natively.
        (
            vec!["work", "project", "source", "alpha", "doc", "synthetic-ref"],
            "work.project.source real write",
        ),
    ] {
        same(&home, &args, label);
    }
    same(
        &home,
        &["work", "project", "update", "alpha", "team", "Synthetic"],
        "work.project.update real write",
    );
    same(
        &home,
        &["work", "project", "prd", "alpha", "--slot", "2"],
        "work.project.prd scaffold",
    );
}

#[test]
fn project_update_leaves_a_non_list_history_to_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "update-history-shape",
        cli: &[],
        files: &[
            PLAIN,
            ZONE,
            (
                "work/projects.yaml",
                "projects:\n  alpha:\n    updates: old\n",
            ),
        ],
    });
    let args = ["work", "project", "update", "alpha", "team", "Ready"];
    assert_refused_unwritten(&home, &args, "updates is a scalar");
    refused(&home, &args, "updates is a scalar");
}

#[test]
fn project_update_forwards_a_naive_clock_on_an_offset_change_day() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "update-offset-change",
        cli: &[],
        files: &[
            PLAIN,
            ("settings.yaml", "timezone: America/Toronto\n"),
            (
                "work/projects.yaml",
                "projects:\n  alpha:\n    updates: []\n",
            ),
        ],
    });
    let args = ["work", "project", "update", "alpha", "team", "Ready"];
    // Toronto changes offset on November 1. Since #3059 that day is no longer
    // handed to Python: the answer and the saved row equal Python's. Use the
    // same wall time on both days: both take the winter offset.
    home.env
        .push(("CAREERBREW_NOW".into(), "2026-11-01T09:00:00".into()));
    let (changed, _) = compare_live(&home, &args, true, "two offsets in one day");
    assert_eq!(changed.code, Some(0));
    assert!(
        changed.stdout.contains("2026-11-01T14:00:00+00:00"),
        "{}",
        changed.stdout
    );
    home.env.last_mut().unwrap().1 = "2026-11-02T09:00:00".into();
    let (saved, _) = compare_live(&home, &args, true, "one offset all day");
    assert_eq!(saved.code, Some(0));
    assert!(
        saved.stdout.contains("2026-11-02T14:00:00+00:00"),
        "{}",
        saved.stdout
    );
}

#[test]
fn project_updates_drop_only_the_oldest_row() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "full-update-history",
        cli: &[],
        files: &[PLAIN, ZONE],
    });
    let mut file = String::from("projects:\n  alpha:\n    updates:\n");
    for i in 0..20 {
        file.push_str(&format!(
            "    - at: '2026-11-19T08:00:00+00:00'\n      kind: team\n      text: entry {i}\n"
        ));
    }
    plant(&home, "work/projects.yaml", &file);
    let args = [
        "work",
        "project",
        "update",
        "alpha",
        "project",
        "  Ready: checked  ",
    ];
    same(&home, &args, "work.project.update full history");
    let result = observe(&home, &args, &Side::Native);
    assert_eq!(result.code, Some(0));
    assert_eq!(
        result
            .events
            .iter()
            .filter(|row| row.contains("event\": \"work.project\""))
            .count(),
        1
    );
    assert!(!result.stdout.contains("Ready: checked"));
    assert!(result
        .events
        .iter()
        .all(|row| !row.contains("Ready: checked")));
    let saved = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
    let saved = careerbrew_setup::value::yaml_read(&saved).unwrap();
    let rows = saved["projects"]["alpha"]["updates"].as_array().unwrap();
    assert_eq!(rows.len(), 20);
    for (i, row) in rows[..19].iter().enumerate() {
        assert_eq!(row["text"], format!("entry {}", i + 1));
    }
    assert_eq!(
        rows[19],
        serde_json::json!({"at":"2026-11-20T09:00:00+00:00","kind":"project","text":"Ready: checked"})
    );
}

#[test]
fn project_update_checks_sealed_and_unsupported_inputs() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "update-sealed",
        cli: &[
            &["machine", "set", "personal"],
            &["data", "encrypt"],
            &["work", "project", "add", "alpha"],
        ],
        files: &[ZONE],
    });
    same(
        &home,
        &["work", "project", "update", "alpha", "approval", "Ready"],
        "sealed project update",
    );
    same(
        &home,
        &["work", "project", "update", "alpha", "other", "révision"],
        "non-ASCII label",
    );
}

/// What one side did, with the new record's random id masked.
fn added(home: &Home, args: &[&str], side: &Side) -> (Option<i32>, String, Vec<String>, String) {
    let seen = observe(home, args, side);
    let yaml = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap_or_default();
    let masked = yaml
        .lines()
        .map(|line| match line.split_once("incarnation_id: ") {
            Some((head, id)) if id.len() >= 32 => format!("{head}incarnation_id: <id>"),
            _ => line.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("\n");
    (seen.code, seen.stdout, seen.events, masked)
}

/// The binary's `added` result, which must be Python's.
fn added_as_python(home: &Home, args: &[&str]) -> (Option<i32>, String, Vec<String>, String) {
    let shown = |(code, stdout, events, yaml): (Option<i32>, String, Vec<String>, String)| {
        json!([code, stdout, events, portable(yaml, &home.aliases)])
    };
    let key = oracle::next_case();
    let want = oracle::answer(&key, oracle::start(home, args), || {
        shown(added(home, args, &Side::Python))
    });
    let native = added(home, args, &Side::Native);
    assert_eq!(shown(native.clone()), want, "{args:?}");
    native
}

/// #1279: `work project add` and `work project check` write natively.
#[test]
fn work_project_add_and_check_write_as_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "add-write",
        cli: PROJECTS,
        files: &[ZONE, PLAIN],
    });
    for args in [
        &["work", "project", "add", "gamma"][..],
        &["work", "project", "add", "delta", "--stale-after", "2w"],
        &[
            "work",
            "project",
            "add",
            "epsilon",
            "--title",
            " Synthetic ",
            "--group",
            "team",
            "--parent",
            "alpha",
            "--link",
            "beta",
            "--link",
            "beta",
            "--kind",
            "none",
        ],
    ] {
        let native = added_as_python(&home, args);
        assert_eq!(native.0, Some(0), "{args:?}");
    }
    // A file path is kept as typed, as Python keeps it.
    let file = &["work", "project", "add", "zeta", "--memory", "notes.md"];
    let native = added_as_python(&home, file);
    assert_eq!(native.0, Some(0), "{file:?}");
    let prep = &["work", "project", "add", "zeta", "--kind", "prep"];
    added_as_python(&home, prep);
    let sourced = prepare_setup(&Setup {
        id: "check-write",
        cli: &[
            &["work", "project", "add", "alpha"],
            &["work", "project", "add", "bare"],
            &["work", "project", "source", "alpha", "doc", "synthetic-one"],
            &["work", "project", "source", "alpha", "doc", "synthetic-two"],
        ],
        files: &[ZONE, PLAIN],
    });
    for args in [
        &["work", "project", "check", "alpha"][..],
        &["work", "project", "check", "alpha", "synthetic-two"],
        &[
            "work",
            "project",
            "check",
            "alpha",
            "synthetic-one",
            "--status",
            "read",
        ],
        &["work", "project", "check", "bare"],
        &["work", "project", "check", "nope"],
    ] {
        same(&sourced, args, "work.project.check");
    }
    for args in [
        &["work", "project", "check", "alpha", "./synthetic-three"][..],
        &[
            "work",
            "project",
            "check",
            "alpha",
            "./synthetic-three",
            "--since",
        ],
        &[
            "work",
            "project",
            "check",
            "alpha",
            "./synthetic-two",
            "--since",
        ],
    ] {
        same(
            &sourced,
            args,
            "work.project.check selects saved references",
        );
    }
}

const WATCH_URL: &str = "https://example.com/doc?q='abc'&version=1";

fn mask_uuid(yaml: &str, token: &str) -> String {
    // A UUID made only of digits needs quotes in YAML. They belong
    // to the generated value, not to the rest of the saved document.
    yaml.replace(&format!("'{token}'"), "<token>")
        .replace(token, "<token>")
}

#[test]
fn quoted_numeric_and_plain_uuid_tokens_compare_equally() {
    let numeric = "12345678901240008012345678901234";
    assert_eq!(
        mask_uuid(&format!("token: '{numeric}'"), numeric),
        "token: <token>"
    );
}

const SOURCE_FILE: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  demo:\n    sources: [{kind: doc, ref: abc}]\n",
);
const REMOVE_DOC: &[&str] = &["work", "project", "source", "demo", "--remove", "abc"];

#[test]
fn trace_failure_after_removal_still_prints_a_working_undo() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "source-trace",
        cli: &[],
        files: &[PLAIN, ZONE, SOURCE_FILE],
    });
    with_env(&mut home, "CAREERBREW_RUST13_WRITE_TRACE", ".");
    for side in binary_and_when_recording(Side::Console) {
        restore(&home);
        let (command, _, _) = take_removal(&home, REMOVE_DOC, &side);
        let undo: Vec<_> = command[1..].iter().map(String::as_str).collect();
        let seen = observe_current(&home, &undo, &side);
        assert_eq!(seen.code, Some(0), "{seen:?}");
        let text = std::fs::read_to_string(home.data.join(SOURCE_FILE.0)).unwrap();
        let saved = careerbrew_setup::value::yaml_read(&text).unwrap();
        assert_eq!(saved["projects"]["demo"]["sources"][0]["ref"], "abc");
    }
}

#[test]
fn failed_project_lock_does_not_create_a_key() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "source-lock",
        cli: &[],
        files: &[ZONE, SOURCE_FILE],
    });
    restore(&home);
    assert!(!std::path::Path::new(&home.key).exists());
    std::fs::create_dir(home.data.join("work/.projects.yaml.lock")).unwrap();
    let seen = observe_current(&home, REMOVE_DOC, &Side::Native);
    assert_eq!(seen.code, Some(64), "{seen:?}");
    assert!(!std::path::Path::new(&home.key).exists());
    assert_eq!(
        std::fs::read_to_string(home.data.join(SOURCE_FILE.0)).unwrap(),
        SOURCE_FILE.1
    );
}

#[test]
fn source_edits_leave_shared_or_incomplete_rows_to_python() {
    strict(NOW);
    const FILES: &[&[(&str,&str)]] = &[
        &[ZONE,PLAIN,("work/projects.yaml","projects:\n  demo: {sources: &watch [{kind: doc, ref: abc}]}\n  other: {sources: *watch}\n")],
        &[ZONE,PLAIN,("work/projects.yaml","projects:\n  demo: {sources: &watch [{kind: doc, ref: abc}]}\n")],
        &[ZONE,PLAIN,("work/projects.yaml","projects:\n  demo: {sources: [{kind: doc, ref: abc}, {kind: doc, ref: abc}, {kind: doc}]}\n")],
    ];
    for &files in FILES {
        let home = prepare_setup(&Setup {
            id: "source-shape",
            cli: &[],
            files,
        });
        assert_refused_unwritten(&home, REMOVE_DOC, "unsafe project source edit");
    }
}

fn take_removal(home: &Home, args: &[&str], side: &Side) -> (Vec<String>, Observed, String) {
    let mut seen = observe_current(home, args, side);
    assert_eq!(seen.code, Some(0), "{args:?}: {seen:?}");
    let line = seen
        .stdout
        .lines()
        .find_map(|l| l.strip_prefix("undo: "))
        .unwrap();
    let command = careerbrew_voice::shlex::split(line).unwrap();
    assert_eq!(
        &command[..5],
        ["careerbrew", "work", "project", "source", "--undo-remove"]
    );
    let token = command[5].clone();
    assert_eq!(token.len(), 32);
    assert!(token
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    assert_eq!(token.as_bytes()[12], b'4');
    assert!(b"89ab".contains(&token.as_bytes()[16]));
    let yaml = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
    assert!(yaml.contains(&token));
    seen.stdout = seen.stdout.replace(&token, "<token>");
    seen.files.retain(|f| !f.starts_with("work/projects.yaml "));
    (command, seen, mask_uuid(&yaml, &token))
}

#[test]
fn the_printed_undo_restores_the_checked_source_once() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "project-source-undo",
        cli: &[
            &["work", "project", "add", "demo"],
            &["work", "project", "source", "demo", "url", WATCH_URL],
            &[
                "work",
                "project",
                "check",
                "demo",
                WATCH_URL,
                "--status",
                "synthetic status",
            ],
            &["work", "project", "reference", "demo", WATCH_URL],
            &["work", "project", "source", "demo", "tracker", "PROJ-12"],
        ],
        files: &[ZONE, PLAIN],
    });
    let read = || std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
    let original = read();
    assert!(original.contains("synthetic status") && original.contains("reference: true"));
    let remove = ["work", "project", "source", "demo", "--remove", WATCH_URL];
    let run = |side: &Side| {
        restore(&home);
        let (command, removed, yaml) = take_removal(&home, &remove, side);
        let saved = careerbrew_setup::value::yaml_read(&yaml).unwrap();
        let project = &saved["projects"]["demo"];
        assert_eq!(project["sources"][0]["ref"], "PROJ-12");
        assert_eq!(project["sources"].as_array().unwrap().len(), 1);
        assert_eq!(project["removed_source"]["index"], 0);
        assert_eq!(project["removed_source"]["source"]["ref"], WATCH_URL);
        let args: Vec<_> = command[1..].iter().map(String::as_str).collect();
        let restored = observe_current(&home, &args, side);
        assert_eq!(restored.code, Some(0), "{restored:?}");
        assert_eq!(read(), original);
        let repeated = observe_current(&home, &args, side);
        assert_eq!(repeated.code, Some(2));
        assert!(repeated.stdout.contains("no longer available"));
        assert_eq!(read(), original);
        json!([
            oracle::result(&removed),
            portable(yaml, &home.aliases),
            oracle::result(&restored),
            oracle::result(&repeated),
        ])
    };
    as_python_and_console(&home, &remove, run);
}

#[test]
fn a_removal_cannot_overwrite_a_later_removal_or_a_readded_source() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "source-collisions",
        cli: &[
            &["work", "project", "add", "demo"],
            &["work", "project", "source", "demo", "repo", "sample/site"],
            &["work", "project", "source", "demo", "url", "sample/site"],
        ],
        files: &[ZONE, PLAIN],
    });
    let read = || std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
    let run = |side: &Side| {
        restore(&home);
        let refuse = |args: &[&str], msg: &str| {
            let before = read();
            let seen = observe_current(&home, args, side);
            assert_eq!(seen.code, Some(2), "{seen:?}");
            assert!(seen.stdout.contains(msg), "{seen:?}");
            assert_eq!(read(), before);
            (seen.stdout, seen.events)
        };
        let ambiguous = refuse(
            &[
                "work",
                "project",
                "source",
                "demo",
                "--remove",
                "sample/site",
            ],
            "multiple sources",
        );
        let remove = |kind| {
            take_removal(
                &home,
                &[
                    "work",
                    "project",
                    "source",
                    "demo",
                    kind,
                    "--remove",
                    "sample/site",
                ],
                side,
            )
        };
        let (first, one, yaml_one) = remove("repo");
        let (second, two, yaml_two) = remove("url");
        assert_ne!(first[5], second[5]);
        let undo = |cmd: &[String], msg| {
            refuse(
                &cmd[1..].iter().map(String::as_str).collect::<Vec<_>>(),
                msg,
            )
        };
        let stale = undo(&first, "no longer available");
        let added = observe_current(
            &home,
            &["work", "project", "source", "demo", "url", "sample/site"],
            side,
        );
        assert_eq!(added.code, Some(0), "{added:?}");
        let duplicate = undo(&second, "already been added");
        json!([
            ambiguous,
            oracle::result(&one),
            portable(yaml_one, &home.aliases),
            oracle::result(&two),
            portable(yaml_two, &home.aliases),
            stale,
            added.stdout,
            duplicate,
            portable(mask_uuid(&read(), &second[5]), &home.aliases),
        ])
    };
    let args = [
        "work",
        "project",
        "source",
        "demo",
        "--remove",
        "sample/site",
    ];
    as_python_and_console(&home, &args, run);
}

#[test]
fn source_edits_preserve_the_file_on_bad_arguments_and_missing_refs() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "source-errors",
        cli: &[&["work", "project", "add", "demo"]],
        files: &[ZONE, PLAIN],
    });
    for tail in [
        &["demo", "--remove", "unknown"][..],
        &["absent", "--remove", "unknown"],
        &["demo", "url", "extra", "--remove", "unknown"],
        &["demo", "url", "--undo-remove", "missing"],
        &["demo", "--undo-remove", "missing"],
    ] {
        let args = [&["work", "project", "source"][..], tail].concat();
        same(&home, &args, "invalid removal or undo");
        let seen = observe(&home, &args, &Side::Native);
        assert_eq!(seen.code, Some(2), "{args:?}");
    }
    let malformed = prepare_setup(&Setup {
        id: "bad-undo-record",
        cli: &[],
        files: &[ZONE, PLAIN, ("work/projects.yaml", "projects:\n  demo:\n    sources: []\n    removed_source: {token: old, index: bad, source: {kind: doc, ref: abc}}\n")],
    });
    assert_refused_unwritten(
        &malformed,
        &["work", "project", "source", "demo", "--undo-remove", "old"],
        "bad stored index",
    );
}

#[test]
fn only_active_projects_and_permitted_watch_fields_reach_the_pipe() {
    strict(NOW);
    const RECORDS: &str = r#"projects:
  waiting:
    status: inactive
    sources: []
  saved:
    archived_at: '2026-11-12T09:00:00+00:00'
    sources: []
  promise:
    kind: promise
    sources: []
  demo:
    title: Private title
    status_reason: Private reason
    sources:
    - kind: tracker
      ref: PROJ-12
      checked_at: '2026-11-19T07:00:00+00:00'
      status: Private status
    updates:
    - at: '2026-11-18T12:00:00+00:00'
      kind: change
      text: Private update
"#;
    let home = prepare_setup(&Setup {
        id: "restricted-watch",
        cli: &[],
        files: &[ZONE, PLAIN, ("work/projects.yaml", RECORDS)],
    });
    for args in [
        &["work", "project", "list", "--json"][..],
        &["work", "project", "list", "--active", "--json"],
        &["work", "project", "list", "--status", "active", "--json"],
    ] {
        let (seen, _) = compare_live(&home, args, true, "restricted watch list");
        assert_eq!(seen.code, Some(0));
        assert!(!seen.stdout.contains("Private"));
        let answer: serde_json::Value = serde_json::from_str(&seen.stdout).unwrap();
        let rows = answer["projects"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row["name"], "demo");
        assert!(row.get("title").is_none());
        assert_eq!(row["status_reason"], "");
        assert!(row["sources"][0].get("status").is_none());
        assert_eq!(row["sources"][0]["stale"], false);
        assert_eq!(row["latest_update"]["kind"], "change");
        assert!(row["latest_update"].get("text").is_none());
    }
    let all = ["work", "project", "list", "--all", "--json"];
    same(&home, &all, "all projects");
    assert_same_tty(&home, &["work", "project", "list", "--json"], "owner list");
}

#[test]
fn inactive_watch_list_leaves_the_active_project_out() {
    strict(NOW);
    let home=prepare_setup(&Setup{
        id:"inactive-watch", cli:&[],
        files:&[ZONE,PLAIN,("work/projects.yaml","projects:\n  waiting: {status: inactive, sources: []}\n  demo: {status: active, sources: []}\n")],
    });
    let inactive = ["work", "project", "list", "--status", "inactive", "--json"];
    let (seen, _) = compare_live(&home, &inactive, true, "inactive projects");
    assert_eq!(seen.code, Some(0));
    let answer: serde_json::Value = serde_json::from_str(&seen.stdout).unwrap();
    let rows = answer["projects"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["name"], "waiting");
}

#[test]
fn the_watch_list_preserves_prep_gates() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "watch-prep",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "work/projects.yaml",
                "projects:\n  demo: {kind: prep, sources: []}\n",
            ),
        ],
    });
    let args = ["work", "project", "list", "--json"];
    let (seen, _) = compare_live(&home, &args, true, "prep gates on a pipe");
    assert_eq!(seen.code, Some(0), "{seen:?}");
    let answer: serde_json::Value = serde_json::from_str(&seen.stdout).unwrap();
    let rows = answer["projects"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["name"], "demo");
    let prep = &rows[0]["prep"];
    assert_eq!(prep["ready"], false);
    assert_eq!(prep["done"], 0);
    let gates = prep["gates"].as_array().unwrap();
    assert!(!gates.is_empty());
    assert_eq!(prep["total"], gates.len());
}

#[test]
fn plugin_watch_list_uses_readers_host_policy_and_redaction_on_a_pipe() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "watch-agent-reader",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "work/projects.yaml",
                "projects:
  demo:
    title: Private title
    sources:
    - {kind: repo, ref: sample/rehearsal, status: Private state}
    - {kind: url, ref: 'https://outside.example.org/doc'}
    - {kind: url, ref: 'https://sub.jira.example.com/item'}
",
            ),
        ],
    });
    let fixtures = repo().join("tests/fixtures");
    install_plugins(
        &home,
        &[
            fixtures.join("plugin-policy-1249"),
            fixtures.join("plugin-1249-company"),
        ],
    );
    let args = ["work", "project", "list", "--json"];
    let (seen, _) = compare_live(&home, &args, true, "plugin watch list");
    assert_eq!(seen.code, Some(0));
    assert!(!seen.stdout.contains("Private"));
    assert!(!seen.stdout.contains("rehearsal"));
    let answer: serde_json::Value = serde_json::from_str(&seen.stdout).unwrap();
    let rows = answer["projects"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    let sources = &rows[0]["sources"];
    assert_eq!(sources[0]["reader"], "agent");
    assert_eq!(sources[0]["ref"], "sample/[REDACTED]");
    assert_eq!(sources[1]["reader"], "you");
    assert_eq!(sources[1]["reference"], true);
    assert_eq!(sources[1]["stale"], false);
    assert_eq!(sources[2]["reader"], "careerbrew");
    assert_eq!(sources[2]["reference"], false);
    assert_eq!(sources[2]["stale"], true);
    plant(
        &home,
        "plugins/demo-route-policy/careerbrew-plugin.yaml",
        "policy: [",
    );
    assert_refused_unwritten(&home, &args, "damaged plugin policy");
}

#[test]
fn project_list_refuses_before_the_plugin_reader_can_create_a_folder() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "watch-missing-plugin",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("work/projects.yaml", "projects: {demo: {sources: []}}"),
        ],
    });
    plant(&home, "plugins.lock.json", r#"{"plugins":{"demo":{}}}"#);
    assert_refused_unwritten(
        &home,
        &["work", "project", "list", "--json"],
        "missing plugin folder",
    );
}

#[test]
fn project_since_reports_only_what_the_saved_rows_can_answer() {
    strict(NOW);
    let home = shown_home(
        "source-report",
        r#"projects:
  bare: {sources: []}
  alpha:
    sources:
      - {kind: repo, ref: demo/new}
      - {kind: url, ref: 'https://example.com/guide', reference: true}
      - {kind: repo, ref: demo/seen, checked_at: '2026-11-18T12:00:00+00:00'}
  auto:
    sources:
      - {kind: url, ref: 'https://example.com/policy'}
  tracked:
    sources:
      - {kind: url, ref: 'https://example.com/status', reference: false, checked_at: '2026-11-18T12:00:00+00:00'}
  local:
    sources:
      - {kind: doc, ref: notes.md, checked_at: '2026-11-18T12:00:00+00:00'}
"#,
    );
    let all = ["work", "project", "check", "alpha", "--since"];
    let (report, _) = compare_live(&home, &all, true, "read-off report");
    assert_eq!(report.code, Some(0));
    for detail in [
        "never checked",
        "skipped: marked as a reference",
        "reading business data is off",
        "read these 2 of 2",
    ] {
        assert!(report.stdout.contains(detail), "{report:?}");
    }
    assert!(report
        .events
        .iter()
        .any(|row| row.contains("work.project") && row.contains("since")));
    for reference in ["demo/new", "https://example.com/guide"] {
        let args = ["work", "project", "check", "alpha", reference, "--since"];
        same(&home, &args, "one literal source");
        assert_same_tty(&home, &args, "a terminal needs no reader for this source");
    }
    for name in ["bare", "missing"] {
        let args = ["work", "project", "check", name, "--since"];
        let (error, _) = compare_live(&home, &args, true, "cannot select any source");
        assert_eq!(error.code, Some(2));
    }
    same(
        &home,
        &["work", "project", "check", "tracked", "--since"],
        "explicitly tracked URL",
    );
    same(
        &home,
        &["work", "project", "check", "auto", "--since"],
        "host policy",
    );
    assert_same_tty(&home, &all, "a terminal reports a missing repo connector");
    same(
        &home,
        &["work", "project", "check", "local", "--since"],
        "missing document and no allowed live reader",
    );
    same(
        &home,
        &["work", "project", "check", "alpha", "other", "--since"],
        "unresolved source selector",
    );
}

#[test]
fn project_since_hands_over_before_splitting_a_sensitive_reference() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "source-report-line-break",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("sensitive-terms.txt", "mintglow\n"),
            (
                "work/projects.yaml",
                r#"projects:
  alpha:
    sources:
      - {kind: memory, ref: "mint\nglow.md"}
"#,
            ),
        ],
    });
    let args = ["work", "project", "check", "alpha", "--since"];
    assert_refused_unwritten(&home, &args, "term spans two lines");
    let key = oracle::next_case();
    let label = "redact the whole reference";
    let inputs = json!([oracle::start(&home, &args), label]);
    let answer = oracle::observed(oracle::answer(&key, inputs, || {
        let (want, served) = common::compare_live(&home, &args, false, label);
        assert!(!served);
        oracle::result(&want)
    }));
    let native = observe(&home, &args, &Side::Native);
    assert_eq!(native.code, Some(64), "{native:?}");
    assert!(native.stdout.is_empty() && native.events.is_empty());
    assert_eq!(answer.code, Some(0));
    assert!(answer.stdout.contains("[REDACTED].md"));
    assert!(!answer.stdout.contains("mint"));
    assert!(!answer.stdout.contains("glow"));
}

#[test]
fn project_since_keeps_sealed_records_and_obeys_plugin_reads() {
    strict(NOW);
    const ROWS: (&str, &str) = (
        "work/projects.yaml",
        "projects:\n  alpha:\n    sources: [{kind: repo, ref: demo/new}]\n",
    );
    let args = ["work", "project", "check", "alpha", "--since"];
    let sealed = prepare_setup(&Setup {
        id: "source-report-sealed",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[ZONE, ROWS],
    });
    same(
        &sealed,
        &args,
        "report leaves the sealed project file intact",
    );
    let plugin = prepare_setup(&Setup {
        id: "source-report-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[ZONE, PLAIN, ROWS],
    });
    same(&plugin, &args, "plugin controls reading");
}

/// Negative controls: the comparison sees a real difference between two
/// served results, and a profile Python cannot read makes every command
/// refuse.
#[test]
fn the_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = projects_home("control");
    let hidden = observe(&home, &["work", "project", "rules", "alpha"], &Side::Native);
    let none = observe(&home, &["work", "project", "rules", "beta"], &Side::Native);
    assert_ne!(hidden, none);
    assert_eq!(hidden.code, Some(3));
    assert_eq!(none.stdout, "no standing rules\n");
    let unknown = observe(
        &home,
        &["work", "project", "archive", "nope"],
        &Side::Native,
    );
    assert!(unknown.stdout.contains("have: alpha, beta, prepper"));
    assert!(unknown
        .files
        .iter()
        .any(|f| f.starts_with("work/.projects.yaml.lock ")));
    let redact = redact_home("control-redact");
    for args in [
        &["checklist"][..],
        &["work", "project", "remove", "alpha"][..],
        &["work", "project", "prd", "alpha", "--slot", "600"][..],
    ] {
        assert_eq!(
            observe(&redact, args, &Side::Native).code,
            Some(64),
            "{args:?}"
        );
    }
}

/// Plaintext projects with sources, a task, a link and a parent: the
/// writers' homes (wave 4).
const WRITERS: &[&[&str]] = &[
    &[
        "work",
        "project",
        "add",
        "alpha",
        "--memory",
        "/nonexistent-synthetic/alpha-notes.md",
    ],
    &[
        "work",
        "project",
        "source",
        "alpha",
        "url",
        "https://example.com/synthetic",
    ],
    &[
        "work",
        "project",
        "source",
        "alpha",
        "repo",
        "example/synthetic",
    ],
    &[
        "work",
        "task",
        "Synthetic task",
        "--hours",
        "1",
        "--why",
        "synthetic",
    ],
    &[
        "work",
        "project",
        "add",
        "beta",
        "--title",
        "Synthetic beta",
        "--group",
        "syn-team",
        "--link",
        "alpha",
    ],
    &["work", "project", "add", "gamma", "--parent", "alpha"],
    &["work", "project", "next", "beta", "t001"],
];

fn writers_home(id: &'static str) -> Home {
    prepare_setup(&Setup {
        id,
        cli: WRITERS,
        files: &[PLAIN, ZONE],
    })
}

#[test]
fn work_project_next_matches_python() {
    strict(NOW);
    let home = writers_home("next");
    for (args, label) in [
        (
            ["work", "project", "next", "alpha", "t001"],
            "work.project.next links a task",
        ),
        (
            ["work", "project", "next", "beta", "t001"],
            "work.project.next already linked",
        ),
        (
            ["work", "project", "next", "alpha", "t999"],
            "work.project.next unknown task",
        ),
        (
            ["work", "project", "next", "nope", "t001"],
            "work.project.next unknown project",
        ),
    ] {
        same(&home, &args, label);
    }
    same(
        &empty_home("next-empty"),
        &["work", "project", "next", "alpha", "t001"],
        "work.project.next no tasks",
    );
    let sealed = prepare_setup(&Setup {
        id: "next-sealed",
        cli: &[
            &["machine", "set", "personal"],
            &["data", "encrypt"],
            &["work", "project", "add", "alpha"],
            &[
                "work",
                "task",
                "Synthetic",
                "--hours",
                "1",
                "--why",
                "synthetic",
            ],
        ],
        files: &[],
    });
    same(
        &sealed,
        &["work", "project", "next", "alpha", "t001"],
        "work.project.next sealed write",
    );
    refused(
        &redact_home("next-redact"),
        &["work", "project", "next", "alpha", "t001"],
        "work.project.next redaction input",
    );
}

#[test]
fn work_project_reference_matches_python() {
    strict(NOW);
    let home = writers_home("reference");
    same(
        &home,
        &[
            "work",
            "project",
            "reference",
            "alpha",
            "https://example.com/synthetic",
        ],
        "work.project.reference on",
    );
    same(
        &home,
        &[
            "work",
            "project",
            "reference",
            "alpha",
            "example/synthetic",
            "--off",
        ],
        "work.project.reference off",
    );
    same(
        &home,
        &["work", "project", "reference", "nope", "x"],
        "work.project.reference unknown project",
    );
    same(
        &home,
        &["work", "project", "reference", "alpha", "no-such-ref"],
        "work.project.reference no literal match",
    );
}

#[test]
fn work_project_memory_matches_python() {
    strict(NOW);
    let home = writers_home("memory");
    same(
        &home,
        &[
            "work",
            "project",
            "memory",
            "gamma",
            "/nonexistent-synthetic/gamma.md",
        ],
        "work.project.memory a file",
    );
    same(
        &home,
        &["work", "project", "memory", "alpha", ""],
        "work.project.memory cleared",
    );
    same(
        &home,
        &[
            "work",
            "project",
            "memory",
            "nope",
            "/nonexistent-synthetic/x.md",
        ],
        "work.project.memory unknown project",
    );
    for (path, label) in [
        (
            "/nonexistent-synthetic/MEMORY.md",
            "work.project.memory an index",
        ),
        ("~/synthetic.md", "work.project.memory home path"),
    ] {
        same(&home, &["work", "project", "memory", "gamma", path], label);
    }
    // A folder gets the research log: the same answer and the same bytes.
    let folder = home._dir.path().join("notes");
    std::fs::create_dir(&folder).unwrap();
    let log = folder.join("gamma-research-log.md");
    let args = &[
        "work",
        "project",
        "memory",
        "gamma",
        folder.to_str().unwrap(),
    ];
    let written = |side: &Side| {
        let seen = observe(&home, args, side);
        let body = std::fs::read_to_string(&log).unwrap();
        std::fs::remove_file(&log).unwrap();
        json!([oracle::result(&seen), portable(body, &home.aliases)])
    };
    let want = as_python(&home, args, written);
    assert_eq!(want[0]["code"], 0);
}

#[test]
fn work_project_set_matches_python() {
    strict(NOW);
    let home = writers_home("set");
    let long = "z".repeat(201);
    for (args, label) in [
        (
            vec!["work", "project", "set", "beta", "--title", "New title"],
            "work.project.set title",
        ),
        (
            vec!["work", "project", "set", "beta", "--group", "none"],
            "work.project.set clear group",
        ),
        (
            vec![
                "work",
                "project",
                "set",
                "gamma",
                "--title",
                "  Padded  ",
                "--group",
                "syn-group",
            ],
            "work.project.set title and group",
        ),
        (
            vec!["work", "project", "set", "alpha"],
            "work.project.set nothing",
        ),
        (
            vec!["work", "project", "set", "beta", "--title", long.as_str()],
            "work.project.set long title",
        ),
        (
            vec!["work", "project", "set", "nope", "--title", "x"],
            "work.project.set unknown project",
        ),
    ] {
        same(&home, &args, label);
    }
    same(
        &home,
        &["work", "project", "set", "beta", "--parent", "alpha"],
        "work.project.set parent",
    );
    same(
        &home,
        &["work", "project", "set", "beta", "--link", "gamma"],
        "work.project.set link",
    );
    for args in [
        &[
            "work",
            "project",
            "set",
            "beta",
            "--kind",
            "prep",
            "--event-on",
            "2026-12-03",
        ][..],
        &["work", "project", "set", "gamma", "--parent", "none"],
        &["work", "project", "set", "beta", "--unlink", "alpha"],
        &["work", "project", "set", "beta", "--unlink", "gamma"],
        &["work", "project", "set", "beta", "--parent", "missing"],
        &[
            "work",
            "project",
            "set",
            "gamma",
            "--kind",
            "prep",
            "--event-on",
            "2026-12-03T14:25",
        ],
    ] {
        same(&home, args, "routine project metadata");
    }
}

#[test]
fn work_project_explain_matches_python() {
    strict(NOW);
    let home = writers_home("explain");
    let example = "skills/careerbrew-project-explainer/references/example-careerbrew.md";
    for (args, label) in [
        (
            vec!["work", "project", "explain", "gamma"],
            "work.project.explain scaffold",
        ),
        (
            vec!["work", "project", "explain", "gamma", "--short"],
            "work.project.explain scaffold short",
        ),
        (
            vec!["work", "project", "explain", "gamma", "--deep"],
            "work.project.explain scaffold deep",
        ),
        (
            vec!["work", "project", "explain", "nope"],
            "work.project.explain unknown project",
        ),
        (
            vec!["work", "project", "explain", "gamma", "--check", example],
            "work.project.explain check passes",
        ),
        (
            vec![
                "work", "project", "explain", "gamma", "--check", example, "--short",
            ],
            "work.project.explain check short fails",
        ),
        (
            vec![
                "work",
                "project",
                "explain",
                "gamma",
                "--check",
                "config/native-routes.txt",
            ],
            "work.project.explain check fails",
        ),
    ] {
        same(&home, &args, label);
    }
    same(
        &home,
        &["work", "project", "explain", "alpha"],
        "work.project.explain project with sources",
    );
    let inside = home.data.join("settings.yaml").display().to_string();
    same(
        &home,
        &["work", "project", "explain", "gamma", "--check", &inside],
        "work.project.explain check inside the data root",
    );
}

/// Negative control for the wave-4 writers: two served writes differ.
#[test]
fn the_writers_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = writers_home("writers-control");
    let on = observe(
        &home,
        &["work", "project", "reference", "alpha", "example/synthetic"],
        &Side::Native,
    );
    let off = observe(
        &home,
        &[
            "work",
            "project",
            "reference",
            "alpha",
            "example/synthetic",
            "--off",
        ],
        &Side::Native,
    );
    assert_eq!(on.code, Some(0));
    assert_ne!(on.files, off.files);
    assert_ne!(on.stdout, off.stdout);
}

/// Writes one data-root file into the live home and its snapshot, after
/// `prepare` (which deletes the event log).
fn plant(home: &Home, rel: &str, text: &str) {
    let live = home.home.parent().unwrap();
    for root in [live.to_path_buf(), live.with_file_name("snap")] {
        let path = root.join("data").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// Timed rows over two ISO weeks, a measured baseline's action included,
/// and a row the reader skips unparsed.
const TIMED_LOG: &str = concat!(
    "{\"event\": \"cli.run\", \"status\": \"ok\", \"saves\": \"day_log\", \"ms\": 30000, \"ts\": \"2026-11-10T10:00:00Z\"}\n",
    "{\"event\": \"api.read\", \"route\": \"today\", \"ts\": \"2026-11-17T09:00:00Z\"}\n",
    "{\"event\": \"cli.run\", \"status\": \"ok\", \"saves\": \"pm_update\", \"ms\": 90000, \"ts\": \"2026-11-17T10:00:00Z\"}\n",
    "{\"event\": \"cli.run\", \"status\": \"fail\", \"saves\": \"pm_update\", \"ms\": 1000, \"ts\": \"2026-11-17T10:05:00Z\"}\n",
    "{\"event\": \"web.timing\", \"saves\": \"standup\", \"step\": \"open\", \"seconds\": 0, \"ts\": \"2026-11-18T10:00:00Z\"}\n",
    "{\"event\": \"web.timing\", \"saves\": \"standup\", \"step\": \"copy\", \"seconds\": 15, \"ts\": \"2026-11-18T10:00:15Z\"}\n",
    "{\"event\": \"web.timing\", \"saves\": \"inbox\", \"step\": \"open\", \"seconds\": 0, \"ts\": \"2026-11-19T10:00:00Z\"}\n",
);

fn time_home(id: &'static str) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[
            (
                "settings.yaml",
                "timezone: Etc/UTC\ntime_baseline_pm_update: 12\n",
            ),
            PLAIN,
        ],
    })
}

#[test]
fn metrics_time_saved_matches_python() {
    strict(NOW);
    // Route key: "metrics.time-saved".
    let empty = prepare_setup(&Setup {
        id: "time-saved-empty",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    same(
        &empty,
        &["metrics", "time-saved"],
        "metrics.time-saved empty",
    );
    same(
        &empty,
        &["metrics", "time-saved", "--json"],
        "metrics.time-saved empty json",
    );
    let home = time_home("time-saved-log");
    plant(&home, "logs/events.jsonl", TIMED_LOG);
    same(&home, &["metrics", "time-saved"], "metrics.time-saved log");
    same(
        &home,
        &["metrics", "time-saved", "--json"],
        "metrics.time-saved log json",
    );
    // An earlier report is rewritten in place.
    let stale = time_home("time-saved-stale");
    plant(&stale, "logs/events.jsonl", TIMED_LOG);
    plant(&stale, "out/time-saved.json", "{}\n");
    same(
        &stale,
        &["metrics", "time-saved"],
        "metrics.time-saved stale",
    );
}

#[test]
fn metrics_time_saved_refuses_what_it_cannot_prove() {
    strict(NOW);
    refused(
        &redact_home("time-saved-redact"),
        &["metrics", "time-saved"],
        "metrics.time-saved redact inputs",
    );
    // A NaN run time: Python sums it; the native reader never guesses.
    let home = time_home("time-saved-nan");
    plant(
        &home,
        "logs/events.jsonl",
        "{\"event\": \"cli.run\", \"status\": \"ok\", \"saves\": \"pm_update\", \"ms\": NaN, \"ts\": \"2026-11-17T10:00:00Z\"}\n",
    );
    let native = observe(&home, &["metrics", "time-saved"], &Side::Native);
    assert_eq!(native.code, Some(64), "NaN row served");
    assert!(native.stdout.is_empty());
    // A stamp outside the one strict shape.
    let home = time_home("time-saved-stamp");
    plant(
        &home,
        "logs/events.jsonl",
        "{\"event\": \"cli.run\", \"status\": \"ok\", \"saves\": \"pm_update\", \"ms\": 1, \"ts\": \"2026-11-17 10:00:00\"}\n",
    );
    let native = observe(&home, &["metrics", "time-saved"], &Side::Native);
    assert_eq!(native.code, Some(64), "odd stamp served");
}

/// Negative control: an empty log and a timed log differ in what is written.
#[test]
fn the_time_saved_comparison_detects_a_planted_difference() {
    strict(NOW);
    let empty = time_home("time-saved-control-empty");
    let full = time_home("time-saved-control-full");
    plant(&full, "logs/events.jsonl", TIMED_LOG);
    let a = observe(&empty, &["metrics", "time-saved"], &Side::Native);
    let b = observe(&full, &["metrics", "time-saved"], &Side::Native);
    assert_eq!(a.code, Some(0));
    assert_eq!(b.code, Some(0));
    assert_ne!(a.stdout, b.stdout);
    assert_ne!(a.files, b.files);
}

/// An explanation that meets the bar: five sections in order, 150+ words.
fn explanation() -> String {
    let words = "a synthetic queue keeps each job in order so that workers take the oldest job first and every result comes back to the caller with its own id and a short status line that names the step";
    let mut out = String::new();
    for section in [
        "## In plain words",
        "## How it works",
        "## Example",
        "## Common mistakes",
        "## In the interview",
    ] {
        out.push_str(&format!("    {section}\n    {words}\n"));
    }
    out
}

fn card(question: &str, extra: &str) -> String {
    format!(
        "- question: \"{question}\"\n  answer: \"A synthetic queue hands out the oldest job first.\"\n  topic: Synthetic Queues\n{extra}  explanation: |\n{}",
        explanation()
    )
}

const CARDS_FILE: &str = "cards-in.yaml";

fn cards_home(id: &'static str, text: &str) -> Home {
    let home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    plant(&home, CARDS_FILE, text);
    home
}

fn cards_path(home: &Home) -> String {
    home.data.join(CARDS_FILE).display().to_string()
}

#[test]
fn cards_publish_dry_run_matches_python() {
    strict(NOW);
    // Route key: "cards.publish".
    let one = cards_home(
        "cards-one",
        &card("What does a synthetic queue widget do?", ""),
    );
    let path = cards_path(&one);
    same(
        &one,
        &["cards", "publish", &path, "--dry-run"],
        "cards.publish dry run one card",
    );
    plant(
        &one,
        "profile.yaml",
        "name: Your Name\nsensitive: [nothing written]\n",
    );
    same(
        &one,
        &["cards", "publish", &path, "--dry-run"],
        "cards.publish redacts its dry run verdict",
    );
    let mixed = format!(
        "{}{}- skip: true\n  source_id: synth01\n  reason: personal\n- skip: true\n{}",
        card("What does a synthetic queue widget do?", ""),
        card(
            "How would you explain a synthetic retry loop?",
            "  private: true\n  source_id: synth02\n  tags: [queues]\n"
        ),
        card(
            "What does a synthetic queue widget do?",
            "  source_id: synth03\n"
        ),
    );
    let mixed = cards_home("cards-mixed", &mixed);
    let path = cards_path(&mixed);
    same(
        &mixed,
        &["cards", "publish", &path, "--dry-run"],
        "cards.publish dry run skips and private",
    );
    let wrapped = format!(
        "cards:\n{}",
        card("What does a synthetic stack widget do?", "")
            .lines()
            .map(|line| format!("  {line}\n"))
            .collect::<String>()
    );
    let wrapped = cards_home("cards-wrapped", &wrapped);
    let path = cards_path(&wrapped);
    same(
        &wrapped,
        &["cards", "publish", &path, "--dry-run"],
        "cards.publish dry run cards map",
    );
    let empty = cards_home("cards-missing", "");
    let missing = empty.data.join("no-such.yaml").display().to_string();
    same(
        &empty,
        &["cards", "publish", &missing, "--dry-run"],
        "cards.publish dry run missing file",
    );
}

#[test]
fn cards_publish_failing_cards_match_python() {
    strict(NOW);
    let text = format!(
        "{}- question: \"Too short?\"\n  answer: \"short\"\n  explanation: \"## In plain words only\"\n- answer: \"no question here at all, synthetic\"\n",
        card("What does a synthetic queue widget do?", "")
    );
    let home = cards_home("cards-failing", &text);
    let path = cards_path(&home);
    same(
        &home,
        &["cards", "publish", &path, "--dry-run"],
        "cards.publish dry run failing cards",
    );
    // A failing card raises before any write, publish or not.
    same(
        &home,
        &["cards", "publish", &path],
        "cards.publish failing cards",
    );
}

#[test]
fn cards_publish_refuses_what_it_cannot_prove() {
    strict(NOW);
    let text = card("What does a synthetic queue widget do?", "");
    let redact = prepare_setup(&Setup {
        id: "cards-redact",
        cli: &[],
        files: &[ZONE, PLAIN, ("sensitive-terms.txt", "synthetic\n")],
    });
    plant(&redact, CARDS_FILE, &text);
    let path = cards_path(&redact);
    same(
        &redact,
        &["cards", "publish", &path, "--dry-run"],
        "cards.publish personal match",
    );
    let args = ["cards", "publish", &path, "--dry-run"];
    let native = observe(&redact, &args, &Side::Native);
    assert_eq!(native.code, Some(1));
    assert!(
        native.stdout.contains("personal data ("),
        "{}",
        native.stdout
    );

    let corporate = prepare_setup(&Setup {
        id: "cards-corporate",
        cli: &[],
        files: &[ZONE, PLAIN, ("machine.yaml", "role: corporate\n")],
    });
    plant(&corporate, CARDS_FILE, &text);
    let path = cards_path(&corporate);
    refused(
        &corporate,
        &["cards", "publish", &path, "--dry-run"],
        "cards.publish corporate role",
    );
    let anchored = cards_home(
        "cards-anchor",
        "- question: &q \"What is a synthetic anchor?\"\n  answer: *q\n",
    );
    let path = cards_path(&anchored);
    same(
        &anchored,
        &["cards", "publish", &path, "--dry-run"],
        "cards.publish yaml anchor",
    );
    // A merge key is read only by Python's loader.
    let merged = cards_home("cards-merge", "- {<<: {question: q}, answer: a}\n");
    let path = cards_path(&merged);
    refused(
        &merged,
        &["cards", "publish", &path, "--dry-run"],
        "cards.publish merge key",
    );
}

/// Negative control: a passing and a failing card differ.
#[test]
fn the_cards_comparison_detects_a_planted_difference() {
    strict(NOW);
    let good = cards_home(
        "cards-control-good",
        &card("What does a synthetic queue widget do?", ""),
    );
    let bad = cards_home(
        "cards-control-bad",
        "- question: \"Too short?\"\n  answer: \"short\"\n",
    );
    let a = observe(
        &good,
        &["cards", "publish", &cards_path(&good), "--dry-run"],
        &Side::Native,
    );
    let b = observe(
        &bad,
        &["cards", "publish", &cards_path(&bad), "--dry-run"],
        &Side::Native,
    );
    assert_eq!(a.code, Some(0));
    assert_eq!(b.code, Some(1));
    assert_ne!(a.stdout, b.stdout);
}

// ---------- wave 7: "work.project.add", "work.project.show",
// "work.project.sync" and "drill.progress" ----------

#[test]
fn work_project_add_errors_match_python() {
    strict(NOW);
    let home = projects_home("add-errors");
    let long_title = "t".repeat(201);
    let long_group = "g".repeat(61);
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["work", "project", "add", "Bad_Name"], "bad name"),
        (vec!["work", "project", "add", "alpha"], "already exists"),
        (
            vec!["work", "project", "add", "gamma", "--stale-after", "0d"],
            "zero days",
        ),
        (
            vec!["work", "project", "add", "gamma", "--stale-after", "soon"],
            "days not a number",
        ),
        (
            vec!["work", "project", "add", "gamma", "--title", &long_title],
            "title too long",
        ),
        (
            vec!["work", "project", "add", "gamma", "--group", &long_group],
            "group too long",
        ),
        (
            vec!["work", "project", "add", "gamma", "--kind", "demo"],
            "unknown kind",
        ),
        (
            vec![
                "work",
                "project",
                "add",
                "gamma",
                "--kind",
                "prep",
                "--event-on",
                "soon",
            ],
            "event day not a date",
        ),
        (
            vec![
                "work",
                "project",
                "add",
                "gamma",
                "--event-on",
                "2026-12-01",
            ],
            "event day without prep",
        ),
        (
            vec!["work", "project", "add", "gamma", "--parent", "ghost"],
            "unknown parent",
        ),
        (
            vec!["work", "project", "add", "gamma", "--parent", "gamma"],
            "own parent",
        ),
        (
            vec![
                "work", "project", "add", "gamma", "--link", "ghost", "--link", "alpha", "--link",
                "gamma", "--link", "ghost",
            ],
            "unknown and own links",
        ),
    ];
    for (args, label) in cases {
        same(&home, &args, &format!("work.project.add {label}"));
    }
}

#[test]
fn work_project_add_normalizes_timed_prep_dates() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "add-prep-dates",
        cli: PROJECTS,
        files: &[ZONE, PLAIN],
    });
    for (date, saved) in [
        ("2026-12-01", "2026-12-01"),
        ("2026-12-01T09:00", "2026-12-01T09:00"),
        ("20261203T14:25", "2026-12-03T14:25"),
    ] {
        let args = [
            "work",
            "project",
            "add",
            "gamma",
            "--kind",
            "prep",
            "--event-on",
            date,
        ];
        let native = added_as_python(&home, &args);
        assert_eq!(native.0, Some(0));
        assert!(
            native.3.contains(&format!("event_on: '{saved}'"))
                || native.3.contains(&format!("event_on: {saved}"))
        );
    }
    same(
        &home,
        &[
            "work", "project", "add", "gamma", "--link", "ghost", "alpha",
        ],
        "work.project.add one flag, many links",
    );
    // A week date is left to `date.fromisoformat`.
    refused(
        &home,
        &[
            "work",
            "project",
            "add",
            "gamma",
            "--event-on",
            "2026-W01-1",
        ],
        "work.project.add week date",
    );
    for date in ["20261203", "2026-W49-4T14:25"] {
        assert_refused_unwritten(
            &home,
            &[
                "work",
                "project",
                "add",
                "gamma",
                "--kind",
                "prep",
                "--event-on",
                date,
            ],
            "nonstandard date before any write",
        );
    }
    same(
        &home,
        &[
            "work",
            "project",
            "set",
            "prepper",
            "--event-on",
            "20261203T14:25",
        ],
        "edit a compact timed date",
    );
}

/// Synthetic records with every row shape `show` prints.
const SHOWN: &str = "projects:
  alpha:
    memory: ''
    stale_after_days: 7
    group: Synthetic group
    links:
    - beta
    sources:
    - kind: repo
      ref: example/synthetic
      checked_at: '2026-11-19T09:00:00+00:00'
      status: ''
    - kind: doc
      ref: notes-a
      checked_at: '2026-11-10T21:00:00+00:00'
      status: ''
      stale_reason: synthetic reason
    - kind: url
      ref: notes-b
      checked_at: null
      status: ''
    - kind: chat
      ref: thread-one
      checked_at: '2026-11-18T09:00:00+00:00'
      status: ''
      reference: true
    proposed:
    - kind: doc
      ref: notes-c
    tasks:
    - t1
    - t2
  beta:
    memory: ''
    stale_after_days: 14
    parent: alpha
    links:
    - alpha
    sources: []
    tasks: []
";

const SHOWN_TASKS: &str = "tasks:
- id: t1
  title: Synthetic open task
  status: open
- id: t2
  title: Synthetic done task
  status: done
";

fn shown_home(id: &'static str, projects: &'static str) -> Home {
    // `Setup` holds static slices: one small leak per test home.
    let files = Box::leak(Box::new([
        ZONE,
        PLAIN,
        ("work/projects.yaml", projects),
        ("work/tasks.yaml", SHOWN_TASKS),
    ]));
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

#[test]
fn work_project_show_matches_python() {
    strict(NOW);
    let home = projects_home("show-plain");
    for (args, label) in [
        (["work", "project", "show", "alpha"], "a plain project"),
        (["work", "project", "show", "beta"], "a titled project"),
        (["work", "project", "show", "ghost"], "an unknown project"),
    ] {
        same(&home, &args, &format!("work.project.show {label}"));
    }
    let shown = shown_home("show-rows", SHOWN);
    same(
        &shown,
        &["work", "project", "show", "alpha"],
        "work.project.show every row shape",
    );
    same(
        &shown,
        &["work", "project", "show", "beta"],
        "work.project.show parent and links",
    );
}

/// `SHOWN` with the text only the owner's terminal gets (#1420).
fn shown_to_owner() -> &'static str {
    let projects = SHOWN
        .replacen(
            "    stale_after_days: 7\n",
            "    stale_after_days: 7\n    title: Synthetic title\n",
            1,
        )
        .replace("status: ''", "status: synthetic note");
    Box::leak(projects.into_boxed_str())
}

#[test]
fn work_project_show_prints_the_owners_form_on_a_terminal() {
    strict(NOW);
    let home = shown_home("show-tty", shown_to_owner());
    for name in ["alpha", "beta"] {
        assert_same_tty(&home, &["work", "project", "show", name], name);
    }
}

#[test]
fn work_project_show_on_a_terminal_with_a_plugin() {
    strict(NOW);
    let plugin = prepare_setup(&Setup {
        id: "show-tty-plugin",
        cli: &[],
        files: &[
            ZONE,
            ("work/projects.yaml", SHOWN),
            ("work/tasks.yaml", SHOWN_TASKS),
        ],
    });
    // The compared listing holds the lock's size, so the lock's source path
    // must have one length on the recorder and on replay.
    let source = plugin.home.join("plugin-acme");
    copy_tree(&repo().join("tests/fixtures/plugin-acme"), &source);
    keep(&plugin);
    install_plugins(&plugin, &[source]);
    assert_same_tty(&plugin, &["work", "project", "show", "alpha"], "plugin");
}

#[test]
fn work_project_show_names_the_matching_agent_reader() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "show-agent-reader",
        cli: &[
            &["plugin", "add", "tests/fixtures/plugin-policy-1249"],
            &["work", "project", "add", "alpha"],
            &["work", "project", "add", "beta"],
            &[
                "work",
                "project",
                "source",
                "alpha",
                "repo",
                "example/synthetic",
            ],
        ],
        files: &[ZONE, PLAIN],
    });
    let (seen, _) = compare_live(
        &home,
        &["work", "project", "show", "alpha"],
        true,
        "plugin reads the repo source",
    );
    assert!(seen.stdout.contains("read by agent"), "{seen:?}");
    assert!(seen.stdout.contains("never checked"));
    assert!(seen.stdout.contains(
        "read it with the agent's own tools, then careerbrew work project check alpha example/synthetic"
    ));
    same(
        &home,
        &["work", "project", "show", "beta"],
        "no source uses a plugin reader",
    );
}

#[test]
fn work_project_show_reports_a_missing_tasks_key_like_python() {
    strict(NOW);
    let home = shown_home(
        "show-missing-tasks",
        "projects: {alpha: {sources: [{kind: repo, ref: example/synthetic}]}}\n",
    );
    let args = ["work", "project", "show", "alpha"];
    let path = home.data.join("work/projects.yaml");
    let before = std::fs::read(&path).unwrap();
    let (seen, _) = compare_live(&home, &args, true, "missing project tasks list");
    assert_eq!(seen.code, Some(2));
    assert_eq!(seen.stdout, "error: 'tasks'\n");
    assert_eq!(std::fs::read(path).unwrap(), before);
}

#[test]
fn work_project_show_refuses_what_it_cannot_prove() {
    strict(NOW);
    let home = projects_home("show-refusals");
    same(
        &home,
        &["work", "project", "show", "prepper"],
        "work.project.show prep project",
    );
    let linked = shown_home(
        "show-link",
        "projects:\n  alpha:\n    sources:\n    - kind: url\n      ref: https://example.test/a\n      checked_at: null\n    tasks: []\n",
    );
    same(
        &linked,
        &["work", "project", "show", "alpha"],
        "work.project.show a link ref",
    );
    let odd_age = shown_home(
        "show-odd-age",
        "projects:\n  alpha:\n    sources:\n    - kind: repo\n      ref: example/synthetic\n      checked_at: '2026-11-19T08:59:00+00:00'\n    tasks: []\n",
    );
    same(
        &odd_age,
        &["work", "project", "show", "alpha"],
        "work.project.show an age between tenths",
    );
    let plugin = shown_home("show-plugin", SHOWN);
    plant(&plugin, "plugins.lock.json", "{\"plugins\": {}}\n");
    same(
        &plugin,
        &["work", "project", "show", "alpha"],
        "work.project.show with an empty plugin lock",
    );
}

#[test]
fn work_project_sync_matches_python() {
    strict(NOW);
    same(
        &projects_home("sync-on"),
        &["work", "project", "sync"],
        "work.project.sync with nothing to sync",
    );
    same(
        &empty_home("sync-empty"),
        &["work", "project", "sync"],
        "work.project.sync with no project",
    );
    let off = prepare_setup(&Setup {
        id: "sync-off",
        cli: PROJECTS,
        files: &[(
            "settings.yaml",
            "timezone: Etc/UTC\nproject_memory_sync: false\n",
        )],
    });
    same(&off, &["work", "project", "sync"], "work.project.sync off");
}

#[test]
fn work_project_sync_repairs_old_refs_as_python_does() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-old-refs",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "work/projects.yaml",
                concat!(
                    "projects:\n",
                    "  alpha:\n",
                    "    memory: notes.md\n",
                    "    sources:\n",
                    "    - kind: chat\n",
                    "      ref: '#C0123ABCD'\n",
                    "      checked_at: '2026-01-01'\n",
                    "      status: seen\n",
                    "      owner_note: synthetic\n",
                    "      stale_reason: old\n",
                    "    - kind: chat\n",
                    "      ref: C0123ABCD\n",
                    "      reference: true\n",
                    "    - kind: repo\n",
                    "      ref: https://github.com/example/demo\n",
                    "      checked_at: null\n",
                    "      status: ''\n",
                ),
            ),
            ("notes.md", "# Synthetic notes\n\nA line the owner wrote.\n"),
        ],
    });
    let args = ["work", "project", "sync"];
    let read = |rel: &str| std::fs::read_to_string(home.data.join(rel)).unwrap();
    let written = |side: &Side| {
        let seen = observe(&home, &args, side);
        json!([
            seen.code,
            seen.stdout,
            portable(read("work/projects.yaml"), &home.aliases),
            portable(read("notes.md"), &home.aliases),
        ])
    };
    as_python(&home, &args, written);
    let (ours, our_notes) = (read("work/projects.yaml"), read("notes.md"));
    assert!(our_notes.contains("A line the owner wrote."), "{our_notes}");
    assert!(!ours.contains("#C0123ABCD"), "{ours}");
}

/// A repaired file this writer cannot save is handed over before any write.
#[test]
fn work_project_sync_hands_over_a_file_it_cannot_save() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-float-key",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "work/projects.yaml",
                "projects:\n  alpha:\n    extra: {1.5: x}\n    sources:\n    - {kind: chat, ref: '#C0123ABCD'}\n",
            ),
        ],
    });
    let mut before = Vec::new();
    walk(&home.data, &home.data, &mut before);
    before.sort();
    let got = observe(&home, &["work", "project", "sync"], &Side::Native);
    assert_eq!(got.code, Some(64), "{got:?}");
    assert_eq!(got.files, before);
}

#[test]
fn work_project_add_refuses_a_memory_index_as_python_does() {
    strict(NOW);
    let home = projects_home("add-index");
    for path in [
        "/nonexistent-synthetic/MEMORY.md",
        "~/MEMORY.md",
        "MEMORY.md",
    ] {
        same(
            &home,
            &["work", "project", "add", "zeta", "--memory", path],
            path,
        );
    }
}

const OPEN_EVENTS: &str = concat!(
    r#"{"at": "2026-11-20T08:00:00+00:00", "id": "ev-1", "rule": "mention", "source": "slack", "title": "Synthetic zeta ask – one", "triage": "ask"}"#,
    "\n",
    r#"{"at": "2026-11-20T08:05:00+00:00", "id": "ev-2", "personal": true, "rule": "default", "source": "slack", "title": "Synthetic aside", "triage": "noise"}"#,
    "\n",
);
const OPEN_ORIGINALS: &str = concat!(
    r#"{"id": "ev-1", "text": "Synthetic zeta original\nsecond line"}"#,
    "\n",
);

#[test]
fn work_feed_open_on_a_terminal_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "feed-open-tty",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("sensitive-terms.txt", "zeta\n"),
            ("work/feed/events.jsonl", OPEN_EVENTS),
            ("work/feed/originals.jsonl", OPEN_ORIGINALS),
        ],
    });
    for id in ["ev-1", "ev-2", "ev-absent"] {
        assert_same_tty(&home, &["work", "feed", "open", id], id);
    }
}

#[test]
fn work_project_sync_on_a_terminal_matches_python() {
    strict(NOW);
    let home = projects_home("sync-tty");
    assert_same_tty(&home, &["work", "project", "sync"], "nothing to sync");
    let home = prepare_setup(&Setup {
        id: "sync-tty-with-evidence",
        cli: &[&["work", "note", "Shipped the synthetic sample"]],
        files: &[ZONE, PLAIN],
    });
    assert_same_tty(&home, &["work", "project", "sync"], "existing evidence");
}

#[test]
fn work_project_sync_with_sources_and_no_memory_matches_python() {
    strict(NOW);
    let home = shown_home("sync-sources", SHOWN);
    let args = ["work", "project", "sync"];
    same(&home, &args, "a project with sources and no memory file");
    assert_same_tty(&home, &args, "the same project on the owner terminal");
}

#[test]
fn work_project_sync_with_an_empty_feed_matches_python() {
    strict(NOW);
    let feed = projects_home("sync-feed");
    plant(&feed, "work/feed/events.jsonl", "");
    same(
        &feed,
        &["work", "project", "sync"],
        "work.project.sync with an empty feed",
    );
}

#[test]
fn project_sync_reads_a_local_memory_file_with_feed_records() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-with-memory-and-feed",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "work/projects.yaml",
                "projects: {alpha: {sources: [], memory: notes.md}}\n",
            ),
            ("notes.md", "# Synthetic working notes\n"),
            (
                "work/feed/events.jsonl",
                r#"{"id":"ev-1","source":"slack","triage":"ask","title":"Synthetic question","at":"2026-11-20T08:00:00+00:00"}"#,
            ),
        ],
    });
    let args = ["work", "project", "sync"];
    let capture = |side: &Side| {
        let mut seen = observe(&home, &args, side);
        // Compare the stored values and keep the other file checks byte-for-byte.
        seen.files.retain(|line| {
            !line.starts_with("work/projects.yaml ") && !line.starts_with("work/memory-sync.json ")
        });
        let yaml = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
        let projects = careerbrew_setup::value::yaml_read(&yaml).unwrap();
        let json = std::fs::read_to_string(home.data.join("work/memory-sync.json")).unwrap();
        let state: serde_json::Value =
            serde_json::from_str(&portable(json, &home.aliases)).unwrap();
        json!([oracle::result(&seen), projects, state])
    };
    let want = as_python_and_console(&home, &args, capture);
    assert_eq!(want[0]["code"], 0, "{want}");
    let stdout = want[0]["stdout"].as_str().unwrap();
    assert!(stdout.contains("1 changed file"), "{want}");
}

const NOTE_PROJECTS: &str = "projects:
  alpha:
    memory: notes.md
    sources:
    - {kind: tracker, ref: SYN-1, checked_at: null, status: ''}
  child:
    parent: alpha
    sources:
    - {kind: chat, ref: '#synthetic', checked_at: null, status: ''}
  outer:
    memory: ../agent-notes.md
    sources:
    - {kind: tracker, ref: OUT-1, checked_at: null, status: ''}
";

/// Every time form Python reads, one item out of the window, one of noise and
/// one personal.
const NOTE_FEED: &str = concat!(
    r#"{"id":"ev-z","source":"slack","triage":"ask","title":"SYN-1 zulu","at":"2026-11-20T08:00Z","url":null}"#,
    "\n",
    r#"{"id":"ev-short","source":"jira","triage":"act","title":"SYN-1 no seconds","at":"2026-11-19T10:00+02:00","url":"https://example.test/a"}"#,
    "\n",
    r#"{"id":"ev-day","source":"jira","title":"SYN-1 a date alone, café naïve 東京 and a title that goes on past one hundred and sixty letters so the writer has to cut it: one two three four five six seven eight nine ten eleven twelve","at":"2026-11-18"}"#,
    "\n",
    r#"{"id":"ev-naive","source":"slack","title":"a question","channel":"synthetic","at":"2026-11-19 11:00","team":["Sam Sample"]}"#,
    "\n",
    r#"{"id":"ev-old","source":"slack","title":"SYN-1 old","at":"2026-11-01"}"#,
    "\n",
    r#"{"id":"ev-noise","source":"slack","triage":"noise","title":"SYN-1 noise","at":"2026-11-19"}"#,
    "\n",
    r#"{"id":"ev-mine","personal":true,"title":"SYN-1 private","at":"2026-11-19"}"#,
    "\n",
    r#"{"id":"ev-never","source":"slack","title":"SYN-1 undated","at":"soon"}"#,
    "\n",
);

const NOTE_EVIDENCE: &str = concat!(
    r#"{"id":"git:synthetic:abc1234","kind":"commit","title":"OUT-1 ship the sample","at":"2026-11-19T12:00:00"}"#,
    "\n",
);

/// Intentional difference (#3309): two projects share one notes file, so the
/// section heading of each note is saved beside the rows. The record lacks it.
fn without_headings(state: &mut Value) {
    for file in state["files"].as_object_mut().into_iter().flatten() {
        file.1.as_object_mut().unwrap().remove("headings");
    }
}

#[test]
fn project_sync_writes_the_notes_python_writes() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-writes-notes",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("work/projects.yaml", NOTE_PROJECTS),
            ("notes.md", "# Synthetic working notes\n"),
            ("work/feed/events.jsonl", NOTE_FEED),
            ("work/evidence.jsonl", NOTE_EVIDENCE),
        ],
    });
    plant(&home, "../agent-notes.md", "# Synthetic agent notes\n");
    let args = ["work", "project", "sync"];
    for terminal in [false, true] {
        let capture = |side: &Side| {
            let mut seen = match (terminal, side) {
                (false, _) => observe(&home, &args, side),
                (true, Side::Native) => native_terminal(&home, &args),
                (true, _) => observe_tty(&home, &args, side),
            };
            // Compare the stored values and keep the other file checks byte-for-byte.
            seen.files.retain(|line| {
                !line.starts_with("work/projects.yaml ")
                    && !line.starts_with("work/memory-sync.json ")
            });
            let read = |rel: &str| std::fs::read_to_string(home.data.join(rel)).unwrap();
            let projects = careerbrew_setup::value::yaml_read(&read("work/projects.yaml")).unwrap();
            let state = portable(read("work/memory-sync.json"), &home.aliases);
            let mut state: Value = serde_json::from_str(&state).unwrap();
            without_headings(&mut state);
            let memory = [read("notes.md"), read("../agent-notes.md")]
                .map(|note| portable(note, &home.aliases));
            json!([oracle::result(&seen), projects, state, memory])
        };
        // Notes are business content: a pipe writes none, the terminal all.
        let count = if terminal {
            "5 new note(s)"
        } else {
            "0 new note(s)"
        };
        // A second run starts from what the first one wrote.
        let twice = |side: &Side| {
            let live = home.home.parent().unwrap();
            let snap = live.with_file_name("snap");
            let kept = live.with_file_name("kept");
            let first = capture(side);
            std::fs::rename(&snap, &kept).unwrap();
            copy_tree(live, &snap);
            let second = capture(side);
            std::fs::remove_dir_all(&snap).unwrap();
            std::fs::rename(&kept, &snap).unwrap();
            let again = second[0]["stdout"].as_str().unwrap();
            assert!(again.contains("0 changed file(s)"), "{second}");
            assert!(again.contains("0 new note(s)"), "{second}");
            assert_eq!(
                second[0]["files"], first[0]["files"],
                "terminal: {terminal}"
            );
            for part in 1..4 {
                assert_eq!(second[part], first[part], "terminal: {terminal}");
            }
            json!([first, second])
        };
        let want = as_python(&home, &args, capture);
        assert_eq!(want[0]["code"], 0, "{want}");
        let stdout = want[0]["stdout"].as_str().unwrap();
        assert!(stdout.contains(count), "{want}");
        as_python_and_console(&home, &args, twice);
    }
}

#[test]
fn project_sync_leaves_unproven_note_inputs_to_python() {
    strict(NOW);
    for (id, feed, notes, served) in [
        (
            "sync-compact-date",
            r#"{"id":"ev-1","title":"SYN-1","at":"20261119T1000"}"#,
            "# Synthetic notes\n",
            false,
        ),
        // Windows line endings are read as Python reads them.
        (
            "sync-crlf-notes",
            r#"{"id":"ev-1","title":"SYN-1","at":"2026-11-19"}"#,
            "# Synthetic notes\r\n",
            true,
        ),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[ZONE, PLAIN, ("work/projects.yaml", NOTE_PROJECTS)],
        });
        plant(&home, "work/feed/events.jsonl", feed);
        plant(&home, "notes.md", notes);
        plant(&home, "../agent-notes.md", "# Synthetic agent notes\n");
        let check = if served { same } else { refused };
        check(&home, &["work", "project", "sync"], id);
    }
}

#[test]
fn drill_progress_matches_python() {
    strict(NOW);
    same(
        &empty_home("drill-empty"),
        &["drill", "progress"],
        "drill.progress before any attempt",
    );
    same(
        &projects_home("drill-projects"),
        &["drill", "progress"],
        "drill.progress beside other data",
    );
}

/// A history with one file of the three, and generated gap items.
#[test]
fn drill_progress_with_a_partial_history_matches_python() {
    strict(NOW);
    let tried = empty_home("drill-attempts");
    plant(&tried, "tutor/attempts.jsonl", "");
    plant(
        &tried,
        "tutor/gap-items.yaml",
        "items:\n- {id: gap-rust-1, topic: Rust, question: q, rubric: concept}\n",
    );
    same(
        &tried,
        &["drill", "progress"],
        "drill.progress with a partial history",
    );
}

#[test]
fn drill_progress_on_a_corporate_machine_matches_python() {
    strict(NOW);
    let corporate = prepare_setup(&Setup {
        id: "drill-corporate",
        cli: &[&["machine", "set", "corporate"]],
        files: &[ZONE],
    });
    same(
        &corporate,
        &["drill", "progress"],
        "drill.progress on a corporate machine",
    );
}

/// Negative control for wave 7: two served reads differ, and the progress
/// page is written.
#[test]
fn the_wave_seven_comparison_detects_a_planted_difference() {
    strict(NOW);
    let shown = shown_home("wave7-control", SHOWN);
    let alpha = observe(&shown, &["work", "project", "show", "alpha"], &Side::Native);
    let beta = observe(&shown, &["work", "project", "show", "beta"], &Side::Native);
    assert_eq!(alpha.code, Some(0));
    assert_eq!(beta.code, Some(0));
    assert_ne!(alpha.stdout, beta.stdout);
    let drill = empty_home("wave7-drill");
    let page = observe(&drill, &["drill", "progress"], &Side::Native);
    assert_eq!(page.code, Some(0));
    assert!(page
        .files
        .iter()
        .any(|f| f.starts_with("out/progress.html ")));
}

// ---------- wave 8: signals ----------

/// One synthetic inbox item as JSON.
fn signal_item(id: &str, kind: &str, status: &str, at: &str, extra: &str) -> String {
    let stamp = if at.is_empty() {
        String::new()
    } else {
        format!(", \"decided_at\": \"{at}\"")
    };
    format!("{{\"id\": \"{id}\", \"kind\": \"{kind}\", \"status\": \"{status}\"{stamp}{extra}}}")
}

/// Decisions of several kinds: a plugin key (weight 0.667), a muted
/// question run (a `pr` source reads as `github`), one Dismiss all group,
/// an old and an open item, a project question stamped only by
/// `created_at` with microseconds, a reset key, and 2 accepts against 28
/// dismissals (weight 0.1875, a tie Python rounds to even).
fn signal_inbox() -> String {
    let mut items = vec![
        signal_item(
            "p1",
            "plugin",
            "accepted",
            "2026-11-10T10:00:00+00:00",
            ", \"origin\": \"plugin:acme\", \"type\": \"proposal\"",
        ),
        signal_item(
            "p2",
            "plugin",
            "dismissed",
            "2026-11-11T10:00:00Z",
            ", \"origin\": \"plugin:acme\"",
        ),
        signal_item(
            "q1",
            "impact",
            "dismissed",
            "2026-11-15T10:00:00",
            ", \"type\": \"question\", \"data\": {\"source\": \"pr\"}",
        ),
        signal_item(
            "q2",
            "impact",
            "dismissed",
            "2026-11-16T12:00:00+02:00",
            ", \"type\": \"question\", \"data\": {\"source\": \"github\"}",
        ),
        signal_item(
            "q3",
            "impact",
            "dismissed",
            "2026-11-17T10:00:00",
            ", \"type\": \"question\", \"data\": {\"source\": \"pr\"}",
        ),
        signal_item(
            "g1",
            "task",
            "dismissed",
            "2026-11-14T10:00:00",
            ", \"decided_group\": \"grp-1\"",
        ),
        signal_item(
            "g2",
            "task",
            "dismissed",
            "2026-11-14T10:00:00",
            ", \"decided_group\": \"grp-1\"",
        ),
        signal_item("old", "task", "dismissed", "2026-06-01T10:00:00", ""),
        signal_item("open", "task", "open", "", ""),
        signal_item(
            "pr1",
            "project",
            "accepted",
            "",
            ", \"created_at\": \"2026-11-19T08:00:00.123456Z\", \"data\": {\"kind\": \"repo\"}",
        ),
        signal_item(
            "c1",
            "competency",
            "answered",
            "2026-11-18",
            ", \"data\": {\"project\": \"billing\"}",
        ),
    ];
    for n in 0..30 {
        let status = if n < 2 { "accepted" } else { "dismissed" };
        items.push(signal_item(
            &format!("t{n}"),
            "label",
            status,
            &format!("2026-11-0{}T{:02}:00:00", 1 + n % 9, n % 24),
            ", \"origin\": \"plugin:beta\"",
        ));
    }
    format!("{{\"items\": [{}]}}", items.join(", "))
}

const SIGNAL_RESETS: &str =
    "{\"resets\": {\"competency|project:billing\": \"2026-11-18T12:00:00+00:00\"}}";

/// Two edited days that cut the synthetic `Alpha` line.
const PM_EDITS: &str = concat!(
    "{\"day\": \"2026-11-17\", \"draft\": \"Alpha: did a thing.\\nBeta: other work.\", \"shown\": \"Alpha: did a thing.\\nBeta: other work.\", \"body\": \"Beta: other work.\"}\n",
    "{\"day\": \"2026-11-18\", \"draft\": \"Alpha: did more.\\nBeta: more work.\", \"shown\": \"Alpha: did more.\\nBeta: more work.\", \"body\": \"Beta: more work.\"}\n",
);

fn signals_home(id: &'static str, inbox: bool, pm: bool) -> Home {
    let home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    if inbox {
        plant(&home, "day/inbox.json", &signal_inbox());
        plant(&home, "day/signal-resets.json", SIGNAL_RESETS);
    }
    if pm {
        plant(&home, "day/pm-edits.jsonl", PM_EDITS);
    }
    home
}

// Intentional difference: a successful JSON reset returns no explanatory text.
#[test]
fn reset_json_counts_one_dismissal() {
    strict(NOW);
    let home = signals_home("signals-empty", false, false);
    let item = signal_item(
        "q1",
        "impact",
        "dismissed",
        "2026-11-20T08:00:00Z",
        r#", "type":"question", "data":{"source":"github"}"#,
    );
    plant(&home, "day/inbox.json", &format!(r#"{{"items":[{item}]}}"#));
    plant(&home, "sensitive-terms.txt", "status\ncount\n");
    let result = observe(
        &home,
        &["signals", "reset", "impact", "github", "--json"],
        &Side::Native,
    );
    assert_eq!(result.code, Some(0));
    let value: Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(value, json!({"status":"ok", "count":1}));
    assert!(home.data.join("day/signal-resets.json").is_file());
}

#[test]
fn signals_matches_python() {
    strict(NOW);
    let empty = signals_home("signals-empty", false, false);
    same(&empty, &["signals"], "signals with no decision");
    same(
        &empty,
        &["signals", "--json"],
        "signals --json with no decision",
    );
    same(
        &empty,
        &["signals", "reset"],
        "signals reset without a kind",
    );
    same(
        &empty,
        &["signals", "reset", "plugin"],
        "signals reset without a source",
    );
    let inbox = signals_home("signals-inbox", true, false);
    same(&inbox, &["signals"], "signals over inbox decisions");
    same(
        &inbox,
        &["signals", "--json"],
        "signals --json over inbox decisions",
    );
    same(
        &inbox,
        &["signals", "reset", "plugin", "plugin:acme"],
        "signals reset of a plugin key",
    );
    same(
        &inbox,
        &["signals", "reset", "impact", "github"],
        "signals reset of a muted question key",
    );
    same(
        &inbox,
        &["signals", "reset", "competency", "project:billing"],
        "signals reset of a key already reset",
    );
    same(
        &inbox,
        &["signals", "reset", "plugin", "plugin:none"],
        "signals reset of an unknown key",
    );
    // The pin has no zone, and no setting names one: it is in the machine's
    // zone, as Python reads it (#1995).
    let mut zoneless = prepare_setup(&Setup {
        id: "signals-unpinned",
        cli: &[],
        files: &[PLAIN],
    });
    plant(&zoneless, "day/inbox.json", &signal_inbox());
    common::with_env(&mut zoneless, "TZ", "America/New_York");
    same(&zoneless, &["signals"], "signals with no zone setting");
    let pm = signals_home("signals-pm", true, true);
    same(&pm, &["signals"], "signals with PM lessons");
    same(
        &pm,
        &["signals", "--json"],
        "signals --json with PM lessons",
    );
    same(
        &pm,
        &["signals", "reset", "cut", "Alpha"],
        "signals reset of a PM label",
    );
    same(
        &pm,
        &["signals", "reset", "cut", "Nowhere"],
        "signals reset of an unknown PM label",
    );
    let sealed = prepare_setup(&Setup {
        id: "signals-sealed",
        cli: &[],
        files: &[ZONE],
    });
    plant(&sealed, "day/inbox.json", &signal_inbox());
    same(
        &sealed,
        &["signals", "reset", "plugin", "plugin:acme"],
        "signals reset into an encrypted folder",
    );
}

#[test]
fn signals_refuses_what_it_cannot_prove() {
    strict(NOW);
    let redact = prepare_setup(&Setup {
        id: "signals-redact",
        cli: &[],
        files: &[ZONE, PLAIN, ODD_PROFILE],
    });
    refused(&redact, &["signals"], "signals with a redaction input");
    let odd = signals_home("signals-odd-stamp", false, false);
    plant(
        &odd,
        "day/inbox.json",
        &format!(
            "{{\"items\": [{}]}}",
            signal_item(
                "x",
                "plugin",
                "dismissed",
                "2026-11-18 10:00",
                ", \"origin\": \"plugin:acme\""
            )
        ),
    );
    same(&odd, &["signals"], "signals with a stamp without seconds");
}

/// The two planted files whose dates are today's are no part of the signature.
fn without_real_clock(name: &str, text: String) -> String {
    match name {
        "day/inbox.json" | "day/pm-edits.jsonl" => "<real clock>".into(),
        _ => text,
    }
}

#[test]
fn signals_reset_on_the_real_clock_matches_python() {
    strict(NOW);
    let mut home = signals_home("signals-real-clock", false, true);
    common::with_env(&mut home, "CAREERBREW_NOW", "");
    // The PM lessons age on the real clock too: date them from today.
    let day = |ago| {
        (chrono::Utc::now() - chrono::Duration::days(ago))
            .format("%Y-%m-%d")
            .to_string()
    };
    let edits = PM_EDITS
        .replace("2026-11-17", &day(2))
        .replace("2026-11-18", &day(1));
    plant(&home, "day/pm-edits.jsonl", &edits);
    let decided = (chrono::Utc::now() - chrono::Duration::minutes(1))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    let item = signal_item(
        "p1",
        "plugin",
        "dismissed",
        &decided,
        ", \"origin\": \"plugin:alpha\"",
    );
    let inbox = format!(r#"{{"items":[{item}]}}"#);
    plant(&home, "day/inbox.json", &inbox);
    for (args, relative, field) in [
        (
            ["signals", "reset", "cut", "Alpha"],
            "day/pm-resets.json",
            "/alpha",
        ),
        (
            ["signals", "reset", "plugin", "plugin:alpha"],
            "day/signal-resets.json",
            "/resets/plugin|plugin:alpha",
        ),
    ] {
        let measure = |side: &Side| {
            let before = chrono::Utc::now().timestamp();
            let mut result = observe(&home, &args, side);
            let after = chrono::Utc::now().timestamp();
            assert_eq!(result.code, Some(0), "{result:?}");
            let mut saved: serde_json::Value =
                serde_json::from_slice(&std::fs::read(home.data.join(relative)).unwrap()).unwrap();
            let field = saved.pointer_mut(field).unwrap();
            let stamp = chrono::DateTime::parse_from_rfc3339(field.as_str().unwrap()).unwrap();
            assert_eq!(stamp.offset().local_minus_utc(), 0);
            assert!((before..=after).contains(&stamp.timestamp()));
            // A reset only reads these two files.
            for (name, planted) in [("day/inbox.json", &inbox), ("day/pm-edits.jsonl", &edits)] {
                let kept = std::fs::read(home.data.join(name)).unwrap();
                assert_eq!(kept, planted.as_bytes(), "{args:?} changed {name}");
            }
            *field = "invocation time".into();
            let prefix = format!("{relative} ");
            // The planted files hold the real clock.
            result.files.retain(|file| {
                !file.starts_with(&prefix)
                    && !file.starts_with("day/inbox.json ")
                    && !file.starts_with("day/pm-edits.jsonl ")
            });
            json!([oracle::result(&result), saved])
        };
        let key = oracle::next_case();
        let start = oracle::start_with(&home, &args, without_real_clock);
        let want = oracle::answer(&key, start, || measure(&Side::Python));
        assert_eq!(measure(&Side::Native), want, "{args:?}");
    }
}

#[test]
fn a_saved_pm_lesson_with_a_unicode_label_can_be_reset() {
    strict(NOW);
    let home = signals_home("signals-unicode-pm-label", false, false);
    plant(
        &home,
        "day/pm-edits.jsonl",
        &PM_EDITS.replace("Alpha", "Café"),
    );
    same(
        &home,
        &["signals", "reset", "cut", "Café"],
        "reset the saved PM label",
    );
    let saved = std::fs::read_to_string(home.data.join("day/pm-resets.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert!(saved["café"].is_string());
}

/// Negative control: decisions and no decisions differ, and a reset
/// writes the resets file.
#[test]
fn the_signals_comparison_detects_a_planted_difference() {
    strict(NOW);
    let empty = signals_home("signals-control-empty", false, false);
    let inbox = signals_home("signals-control-inbox", true, false);
    let none = observe(&empty, &["signals"], &Side::Native);
    let some = observe(&inbox, &["signals"], &Side::Native);
    assert_eq!(none.code, Some(0));
    assert_eq!(some.code, Some(0));
    assert_ne!(none.stdout, some.stdout);
    let before = observe(&inbox, &["signals", "--json"], &Side::Native);
    let reset = observe(
        &inbox,
        &["signals", "reset", "plugin", "plugin:acme"],
        &Side::Native,
    );
    assert_eq!(reset.code, Some(0));
    assert_ne!(before.files, reset.files);
}

// ---------- wave 9: telemetry and indie review ----------

/// `observe` with extra environment variables on every side (the shared
/// harness clears the environment; telemetry reads `DO_NOT_TRACK` and
/// `CAREERBREW_POSTHOG_KEY`). Copied from `step_rust05.rs`.
fn observe_env(home: &Home, args: &[&str], side: &Side, extra: &[(&str, &str)]) -> Observed {
    restore(home);
    let mut cmd = match side {
        Side::Python => {
            let mut cmd = python(home, args);
            cmd.env("CAREERBREW_NATIVE", "off");
            cmd
        }
        Side::Console => {
            let mut cmd = python(home, args);
            cmd.env("CAREERBREW_NATIVE_BIN", &home.console_bin);
            cmd
        }
        Side::Native => {
            let mut cmd = std::process::Command::new(BIN);
            cmd.args(args);
            base(&mut cmd, home);
            cmd
        }
    };
    for (key, value) in extra {
        cmd.env(key, value);
    }
    let output = cmd.output().unwrap();
    let mut files = Vec::new();
    walk_with(&home.data, &home.data, &mut files, &home.aliases);
    files.sort();
    let events = std::fs::read_to_string(home.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(normalize)
        .collect();
    Observed {
        code: output.status.code(),
        stdout: portable(String::from_utf8(output.stdout).unwrap(), &home.aliases),
        files,
        events,
    }
}

/// `assert_same` with extra environment variables.
fn same_env(
    home: &Home,
    args: &[&str],
    extra: &[(&str, &str)],
    must_serve: bool,
    label: &str,
) -> bool {
    let key = oracle::next_case();
    let inputs = json!([oracle::start(home, args), extra, label]);
    let saved = oracle::answer(&key, inputs, || {
        let want = observe_env(home, args, &Side::Python, extra);
        let direct = observe_env(home, args, &Side::Native, extra);
        let served = direct.code != Some(64);
        if served {
            assert_eq!(direct, want, "{label}: {args:?} natively");
        }
        let mut console = observe_env(home, args, &Side::Console, extra);
        if !served {
            if let Some(at) = console
                .events
                .iter()
                .position(|row| row.contains("cli.native_unsupported"))
            {
                console.events.remove(at);
            }
        }
        assert_eq!(console, want, "{label}: {args:?} via the console script");
        json!({"served": served, "python": oracle::result(&want)})
    });
    let direct = observe_env(home, args, &Side::Native, extra);
    if must_serve {
        assert_ne!(direct.code, Some(64), "{label}: {args:?} refused natively");
    }
    let mut saved = saved;
    common::named_json_list(args, &mut saved["python"]["stdout"]);
    oracle::compare(&saved, &direct, must_serve, label)
}

const INSTALL_ID: &str = "0123456789abcdef0123456789abcdef";
const NO_KEY: &[(&str, &str)] = &[("CAREERBREW_POSTHOG_KEY", "")];
const TRACK_NO_KEY: &[(&str, &str)] = &[("CAREERBREW_POSTHOG_KEY", ""), ("DO_NOT_TRACK", "0")];
const TRACK_KEY: &[(&str, &str)] = &[
    ("CAREERBREW_POSTHOG_KEY", "phc_synthetic0key"),
    ("DO_NOT_TRACK", "0"),
];
const TRACK_BAD_KEY: &[(&str, &str)] = &[
    ("CAREERBREW_POSTHOG_KEY", "not-a-key"),
    ("DO_NOT_TRACK", "0"),
];

fn files(list: Vec<(&'static str, &'static str)>) -> &'static [(&'static str, &'static str)] {
    Box::leak(list.into_boxed_slice())
}

fn state(extra: &str) -> &'static str {
    Box::leak(format!("{{\"install_id\": \"{INSTALL_ID}\"{extra}}}").into_boxed_str())
}

fn telemetry_home(id: &'static str, settings: &'static str, state_json: &'static str) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: files(vec![
            PLAIN,
            ("settings.yaml", settings),
            ("telemetry.json", state_json),
        ]),
    })
}

const YES: &str = "telemetry_consent: 'yes'\n";
const YES_TIME: &str = ", \"telemetry_consent_time\": \"2026-11-01T09:00:00Z\"";

fn machine_telemetry_home(machine: &'static str) -> Home {
    prepare_setup(&Setup {
        id: "corporate-telemetry",
        cli: &[],
        files: files(vec![
            PLAIN,
            ("settings.yaml", YES),
            ("machine.yaml", machine),
            ("telemetry.json", state(YES_TIME)),
        ]),
    })
}

#[test]
fn corporate_or_unreadable_role_blocks_posthog_even_after_a_yes() {
    strict(NOW);
    let no_role = "machine.yaml names no known role. Run `careerbrew machine set personal` or `careerbrew machine set corporate`.";
    for (machine, reason) in [
        (
            "role: corporate\n",
            "PostHog is disabled on corporate machines",
        ),
        (
            "role: [\n",
            "PostHog is disabled because machine.yaml is unreadable. Repair the file and retry.",
        ),
        ("", no_role),
        ("label: test\n", no_role),
        ("role: unknown\n", no_role),
        ("role: Personal\n", no_role),
        // A merge key gives the role, as PyYAML reads it (#2381).
        (
            "base: &base {role: corporate}\n<<: *base\n",
            "PostHog is disabled on corporate machines",
        ),
    ] {
        let home = machine_telemetry_home(machine);
        for sub in ["on", "send", "status"] {
            let args = ["telemetry", sub];
            let got = observe_env(&home, &args, &Side::Native, TRACK_NO_KEY);
            assert_eq!(got.code, Some(if sub == "on" { 2 } else { 0 }));
            let line = match sub {
                "on" => format!("error: {reason}"),
                "send" => format!("nothing sent: {reason}"),
                _ => format!("telemetry: off ({reason})"),
            };
            assert_eq!(got.stdout.lines().next(), Some(line.as_str()));
            if sub == "on" {
                assert!(got.events.is_empty());
                assert!(!home.data.join(".settings.yaml.lock").exists());
                assert_eq!(
                    std::fs::read_to_string(home.data.join("settings.yaml")).unwrap(),
                    YES
                );
                assert_eq!(
                    std::fs::read_to_string(home.data.join("telemetry.json")).unwrap(),
                    state(YES_TIME)
                );
            }
            same_env(&home, &args, TRACK_NO_KEY, true, "corporate guard");
        }
    }
}

fn assert_unreadable(got: &Observed) {
    assert_eq!(got.code, Some(2), "{got:?}");
    assert!(
        got.stdout
            .starts_with("error: Telemetry cannot read its files"),
        "{got:?}"
    );
    assert!(got.events.is_empty(), "{got:?}");
}

#[test]
fn a_merged_personal_role_reads_as_python_does() {
    strict(NOW);
    let home = machine_telemetry_home("base: &base {role: personal}\n<<: *base\n");
    same_env(
        &home,
        &["telemetry", "status"],
        TRACK_NO_KEY,
        true,
        "merged role",
    );
}

#[test]
fn corporate_guard_never_trusts_a_duplicate_role() {
    strict(NOW);
    for machine in [
        "role: corporate\nrole: personal\n",
        "role: personal\nrole: corporate\n",
    ] {
        let h = machine_telemetry_home(machine);
        let args = ["telemetry", "on"];
        same_env(&h, &args, TRACK_NO_KEY, true, "duplicate role");
        let got = observe_env(&h, &args, &Side::Native, TRACK_NO_KEY);
        assert_eq!(got.code, Some(2), "{got:?}");
        assert!(got.stdout.contains("no known role"), "{got:?}");
    }
}

#[test]
fn corporate_guard_accepts_personal_files_without_rewriting_them() {
    strict(NOW);
    for machine in [
        "role: personal\nday: 2026-12-22\n",
        "role: personal\nweight: 1.25\n",
        "\u{feff}role: personal\n",
    ] {
        let home = machine_telemetry_home(machine);
        let args = ["telemetry", "on"];
        same_env(&home, &args, TRACK_NO_KEY, true, "personal role");
        let got = observe_env(&home, &args, &Side::Native, TRACK_NO_KEY);
        assert_eq!(got.code, Some(0), "{got:?}");
        assert_eq!(
            std::fs::read_to_string(home.data.join("machine.yaml")).unwrap(),
            machine
        );
    }
}

#[test]
fn corporate_guard_leaves_ambiguous_personal_files_to_python() {
    strict(NOW);
    for machine in [
        "role: personal\r\n",
        "label: test\u{85}role: personal\n",
        "label: test\u{2028}role: personal\n",
        "label: test\u{2029}role: personal\n",
    ] {
        let home = machine_telemetry_home(machine);
        let args = ["telemetry", "on"];
        assert_unreadable(&observe_env(&home, &args, &Side::Native, TRACK_NO_KEY));
        let key = oracle::next_case();
        let start = oracle::start(&home, &args);
        let code = oracle::answer(&key, start, || {
            json!(observe_env(&home, &args, &Side::Python, TRACK_NO_KEY).code)
        });
        assert_eq!(code, 0, "Python reads it");
    }
}

#[test]
fn telemetry_status_matches_python() {
    strict(NOW);
    // Route key: "telemetry.status".
    let unset = telemetry_home("tel-unset", "{}\n", state(""));
    same_env(
        &unset,
        &["telemetry", "status"],
        NO_KEY,
        true,
        "telemetry.status unset off",
    );
    same_env(
        &unset,
        &["telemetry", "status"],
        TRACK_NO_KEY,
        true,
        "telemetry.status unset",
    );
    let said_no = telemetry_home(
        "tel-no",
        "telemetry_consent: 'no'\n",
        state(", \"last_send_day\": \"2026-11-19\""),
    );
    same_env(
        &said_no,
        &["telemetry", "status"],
        TRACK_KEY,
        true,
        "telemetry.status no",
    );
    let legacy = telemetry_home(
        "tel-legacy",
        "telemetry: false\n",
        state(", \"last_send_day\": \"\""),
    );
    same_env(
        &legacy,
        &["telemetry", "status"],
        TRACK_KEY,
        true,
        "telemetry.status old false",
    );
    let yes = telemetry_home("tel-yes", YES, state(YES_TIME));
    for (extra, label) in [
        (TRACK_KEY, "telemetry.status on"),
        (TRACK_BAD_KEY, "telemetry.status bad key"),
        (TRACK_NO_KEY, "telemetry.status no key"),
        (NO_KEY, "telemetry.status yes but switch"),
        (
            &[
                ("CAREERBREW_POSTHOG_KEY", ""),
                ("DO_NOT_TRACK", "0"),
                ("CAREERBREW_TELEMETRY", " 0 "),
            ][..],
            "telemetry.status switch",
        ),
        (
            &[
                ("CAREERBREW_POSTHOG_KEY", "phc_x\n"),
                ("DO_NOT_TRACK", "0"),
                ("CI", ""),
            ][..],
            "telemetry.status ci",
        ),
    ] {
        same_env(&yes, &["telemetry", "status"], extra, true, label);
    }
    let corporate = prepare_setup(&Setup {
        id: "tel-corporate",
        cli: &[],
        files: files(vec![
            PLAIN,
            ("machine.yaml", "role: corporate\n"),
            ("telemetry.json", state(", \"offset\": 12")),
        ]),
    });
    same_env(
        &corporate,
        &["telemetry", "status"],
        TRACK_NO_KEY,
        true,
        "telemetry.status corporate",
    );
}

/// No key variable: both sides ask the Keychain. A fake `security`, first
/// in `PATH`, answers, so no test reads the real login Keychain.
#[test]
fn telemetry_status_reads_the_keychain_like_python() {
    strict(NOW);
    let track: &[(&str, &str)] = &[("DO_NOT_TRACK", "0")];
    for (id, answer) in [
        ("tel-kc-none", "exit 44"),
        ("tel-kc-key", "printf 'phc_%s\\n' synthetic0key"),
        ("tel-kc-odd", "echo not-a-key"),
    ] {
        // Python looks twice after a yes, and once when the answer blocks.
        for (settings, state_json, python_looks) in
            [(YES, state(YES_TIME), 2), ("{}\n", state(""), 1)]
        {
            let mut h = telemetry_home(id, settings, state_json);
            // Inside the home, so that its path is the same in each record.
            let log = h._dir.path().join("security.log");
            let body = format!("echo \"$*\" >> '{}'\n{answer}", log.display());
            fake_tools(&mut h, &[("security", &body)]);
            same_env(&h, &["telemetry", "status"], track, true, id);
            // One lookup by the binary. The recorder also runs Python, the
            // binary and the console script once more.
            let asked = std::fs::read_to_string(&log).unwrap();
            let expected = if oracle::recording() {
                python_looks + 3
            } else {
                1
            };
            assert_eq!(asked.lines().count(), expected, "{id}: {asked}");
        }
    }
    // No `security` tool at all.
    let mut bare = telemetry_home("tel-kc-tool", "{}\n", state(""));
    bare.path = "/nonexistent".to_owned();
    // telemetry.status with no Keychain tool.
    let args = ["telemetry", "status"];
    as_python(&bare, &args, |side| {
        oracle::result(&observe_env(&bare, &args, side, track))
    });
}

/// A home whose one installed plugin has the given synthetic policy.
fn telemetry_plugin_home(id: &'static str, policy: &str) -> Home {
    let h = prepare_setup(&Setup {
        id,
        cli: &[],
        files: files(vec![
            PLAIN,
            ("settings.yaml", YES),
            ("telemetry.json", state(YES_TIME)),
        ]),
    });
    let manifest = format!(
        "name: test-policy\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic policy.\npolicy:\n  {policy}\n"
    );
    let plugin = h.home.join("policy-plugin");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(plugin.join("careerbrew-plugin.yaml"), manifest).unwrap();
    keep(&h);
    install_plugins(&h, &[plugin]);
    h
}

/// Runs the binary with a fake `security` that records its calls, against
/// Python's recorded answer. Python looks up once or twice, the binary once.
/// Returns Python's count.
fn same_keychain_calls(mut h: Home, track: &[(&str, &str)], answer: &str, label: &str) -> usize {
    let log = h._dir.path().join("security.log");
    let body = format!("echo \"$*\" >> '{}'\n{answer}", log.display());
    fake_tools(&mut h, &[("security", &body)]);
    let asked = || std::fs::read_to_string(&log).map_or(0, |text| text.lines().count());
    let args = ["telemetry", "status"];
    let key = oracle::next_case();
    let inputs = json!([oracle::start(&h, &args), track, label]);
    let saved = oracle::answer(&key, inputs, || {
        let want = observe_env(&h, &args, &Side::Python, track);
        json!({"asked": asked(), "python": oracle::result(&want)})
    });
    let python_asked = usize::try_from(saved["asked"].as_u64().unwrap()).unwrap();
    let before = asked();
    let direct = observe_env(&h, &args, &Side::Native, track);
    assert_eq!(oracle::result(&direct), saved["python"], "{label}");
    assert_eq!(asked() - before, python_asked.min(1), "{label}: lookups");
    python_asked
}

/// Each reason that blocks sending, read through the Keychain.
#[test]
fn telemetry_status_reads_the_keychain_when_blocked() {
    strict(NOW);
    const KEY: &str = "printf 'phc_%s\\n' synthetic0key";
    let track: &[(&str, &str)] = &[("DO_NOT_TRACK", "0")];
    for (machine, label) in [
        ("role: corporate\n", "corporate machine file"),
        ("day: 2026-12-22\n", "machine file with no role"),
    ] {
        same_keychain_calls(machine_telemetry_home(machine), track, KEY, label);
    }
    let yes = telemetry_home("tel-kc-dnt", YES, state(YES_TIME));
    same_keychain_calls(yes, &[], KEY, "do not track");
    let off = telemetry_plugin_home("tel-kc-plugin-off", "telemetry: false");
    same_keychain_calls(off, track, KEY, "plugin telemetry off");
    let env_only = telemetry_plugin_home("tel-kc-env-only", "secret_backends: [env]");
    let asked = same_keychain_calls(env_only, track, KEY, "no keychain backend");
    assert_eq!(asked, 0, "a disallowed backend is never asked");
    let spaced = telemetry_home("tel-kc-spaced", YES, state(YES_TIME));
    let answer = "printf '  phc_%s  \\n' synthetic0key";
    same_keychain_calls(spaced, track, answer, "a value with spaces around it");
}

/// The bytes of `telemetry.json` after the write match Python's.
#[test]
fn telemetry_status_writes_the_same_bytes() {
    strict(NOW);
    for (id, state_json) in [
        ("tel-bytes-sent", "{\"last_send_day\": \"2026-11-19\"}"),
        (
            "tel-bytes-invalid",
            "{\"install_id\": \"not-an-id\", \"last_send_day\": \"2026-11-19\"}",
        ),
    ] {
        let h = telemetry_home(id, "{}\n", state_json);
        let run = |side: &Side| {
            let got = observe_env(&h, &["telemetry", "status"], side, NO_KEY);
            assert_eq!(got.code, Some(0), "{id}: {got:?}");
            let saved = std::fs::read_to_string(h.data.join("telemetry.json")).unwrap();
            let parsed: serde_json::Value = serde_json::from_str(&saved).unwrap();
            let fresh = parsed["install_id"].as_str().unwrap().to_owned();
            assert_eq!(fresh.len(), 32, "{id}: {saved}");
            json!(saved.replace(&fresh, "ID"))
        };
        as_python(&h, &["telemetry", "status"], run);
    }
}

/// No saved install id: each side writes its own random one.
#[test]
fn telemetry_status_writes_a_random_install_id() {
    strict(NOW);
    let fresh = telemetry_home("tel-fresh", "{}\n", "{}");
    let run = |side: &Side| {
        let got = observe_env(&fresh, &["telemetry", "status"], side, NO_KEY);
        let saved = std::fs::read_to_string(fresh.data.join("telemetry.json")).unwrap();
        let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
        let id = saved["install_id"].as_str().unwrap().to_owned();
        assert_eq!(id.len(), 32, "{id}");
        assert_eq!(&id[12..13], "4", "{id}");
        assert!("89ab".contains(&id[16..17]), "{id}");
        assert!(got.stdout.contains(&id), "{got:?}");
        (got.code, got.stdout.replace(&id, "ID"), got.events, id)
    };
    let shown = |got: &(Option<i32>, String, Vec<String>, String)| json!([got.0, got.1, got.2]);
    let key = oracle::next_case();
    let start = oracle::start(&fresh, &["telemetry", "status"]);
    let want = oracle::answer(&key, start, || shown(&run(&Side::Python)));
    let first = run(&Side::Native);
    let second = run(&Side::Native);
    assert_eq!(shown(&first), want, "telemetry.status fresh install");
    assert_ne!(first.3, second.3, "the id is random");
}

#[test]
fn telemetry_status_refuses_what_it_cannot_prove() {
    strict(NOW);
    let unset = telemetry_home("tel-refuse", "{}\n", state(""));
    // An endpoint override.
    same_env(
        &unset,
        &["telemetry", "status"],
        &[
            ("CAREERBREW_POSTHOG_KEY", ""),
            ("CAREERBREW_TELEMETRY_URL", "https://example.test"),
        ],
        true,
        "telemetry.status endpoint",
    );
    // A yes with no time gets one, so nothing from before it is pending.
    let stamp = telemetry_home("tel-stamp", YES, state(""));
    let direct = observe_env(
        &stamp,
        &["telemetry", "status"],
        &Side::Native,
        TRACK_NO_KEY,
    );
    assert_eq!(direct.code, Some(0), "telemetry.status consent stamp");
    assert!(direct.stdout.contains("pending: 0 event(s)"), "{direct:?}");
    // A profile that is not a map.
    let terms = prepare_setup(&Setup {
        id: "tel-terms",
        cli: &[],
        files: files(vec![PLAIN, ("telemetry.json", state("")), ODD_PROFILE]),
    });
    assert!(!same_env(
        &terms,
        &["telemetry", "status"],
        NO_KEY,
        false,
        "telemetry.status terms"
    ));
}

#[test]
fn telemetry_on_matches_python() {
    strict(NOW);
    // Route key: "telemetry.on".
    let yes = telemetry_home("on-yes", YES, state(YES_TIME));
    for (extra, label) in [
        (&[][..], "telemetry.on again"),
        (TRACK_KEY, "telemetry.on with key"),
        (TRACK_NO_KEY, "telemetry.on no key"),
        (TRACK_BAD_KEY, "telemetry.on bad key"),
    ] {
        same_env(&yes, &["telemetry", "on"], extra, true, label);
    }
    // Saved install numbers stay put while a switch is set.
    let install = telemetry_home(
        "on-install",
        "ladder: generic-swe\ntelemetry_consent: 'yes'\n",
        state(", \"install\": {\"duration_ms\": 5, \"ok\": true}, \"telemetry_consent_time\": \"2026-11-01T09:00:00Z\""),
    );
    same_env(
        &install,
        &["telemetry", "on"],
        &[],
        true,
        "telemetry.on install held",
    );
    let sent = telemetry_home(
        "on-sent",
        YES,
        state(", \"install\": {\"duration_ms\": 5, \"ok\": true}, \"install_sent\": true, \"telemetry_consent_time\": \"2026-11-01T09:00:00Z\""),
    );
    same_env(
        &sent,
        &["telemetry", "on"],
        TRACK_NO_KEY,
        true,
        "telemetry.on install sent",
    );
    let emit = telemetry_home(
        "on-emit",
        YES,
        state(", \"install\": {\"duration_ms\": 5, \"ok\": true}, \"telemetry_consent_time\": \"2026-11-01T09:00:00Z\""),
    );
    same_env(
        &emit,
        &["telemetry", "on"],
        TRACK_NO_KEY,
        true,
        "telemetry.on install event",
    );
}

#[test]
fn telemetry_on_reads_the_keychain_like_python() {
    strict(NOW);
    let track: &[(&str, &str)] = &[("DO_NOT_TRACK", "0")];
    for (id, answer) in [
        ("on-kc-key", "printf 'phc_%s\\n' synthetic0key"),
        ("on-kc-none", "exit 44"),
    ] {
        let mut h = telemetry_home(id, YES, state(YES_TIME));
        fake_tools(&mut h, &[("security", answer)]);
        same_env(&h, &["telemetry", "on"], track, true, id);
    }
}

/// Only events after the yes, from the fixed list, on whole lines count.
#[test]
fn telemetry_status_counts_pending_events_like_python() {
    strict(NOW);
    const LOG: &str = concat!(
        "{\"event\":\"cli.run\",\"ts\":\"2099-01-01T00:00:00Z\",\"command\":\"status\"}\n",
        "{\"event\":\"cli.run\",\"ts\":\"2001-01-01T00:00:00Z\"}\n",
        "{\"event\":\"not.listed\",\"ts\":\"2099-01-01T00:00:00Z\"}\n",
        "not json\n",
        "{\"event\":\"cli.run\",\"ts\":\"2099-01-01T00:00:01Z\"}\n",
        "{\"event\":\"cli.run\",\"ts\":\"2099-01-01T00:00:02Z\"}",
    );
    let mut h = prepare_setup(&Setup {
        id: "tel-pending",
        cli: &[],
        files: files(vec![
            PLAIN,
            ("settings.yaml", YES),
            ("telemetry.json", state(YES_TIME)),
        ]),
    });
    // The setup removes the event log, so plant it afterwards.
    plant(&h, "logs/events.jsonl", LOG);
    // The dry run prints this machine and this version.
    let version = careerbrew_reports::version();
    h.aliases.push((
        format!("\"app_version\": \"{version}\""),
        "\"app_version\": \"<version>\"",
    ));
    for os in ["\"os\": \"linux\"", "\"os\": \"darwin\""] {
        h.aliases.push((os.into(), "\"os\": \"<os>\""));
    }
    for arch in ["\"arch\": \"x64\"", "\"arch\": \"arm64\""] {
        h.aliases.push((arch.into(), "\"arch\": \"<arch>\""));
    }
    same_env(
        &h,
        &["telemetry", "status"],
        TRACK_KEY,
        true,
        "telemetry.status pending",
    );
    for args in [
        &["telemetry", "send", "--dry-run"][..],
        &["telemetry", "send", "--dry-run", "--json"],
    ] {
        same_env(&h, args, TRACK_KEY, true, "telemetry.send dry run");
    }
    // A dead collector: the events stay queued.
    let dead = [
        TRACK_KEY[0],
        TRACK_KEY[1],
        ("CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:9"),
    ];
    same_env(
        &h,
        &["telemetry", "send"],
        &dead,
        true,
        "telemetry.send dead",
    );
}

/// Terms these commands print. `stale after` matches the flag name across
/// its hyphen.
const SAY_TERMS: (&str, &str) = (
    "sensitive-terms.txt",
    "alpha\nstanding rules\nproject\nbaseline\ngetting started\ntelemetry\nstale after\nnothing is sent\n",
);

/// Every command prints through `say`: with terms to redact, the native
/// lines are Python's lines. A `--json` form printed with `print` stays as
/// it is.
#[test]
fn lines_are_redacted_as_say_does() {
    strict(NOW);
    let home = checkout_home(&Setup {
        id: "say-terms",
        cli: &[],
        files: files(vec![
            PLAIN,
            ("settings.yaml", YES),
            ("telemetry.json", state(YES_TIME)),
            SAY_TERMS,
        ]),
    });
    let native = |args: &[&str]| observe_env(&home, args, &Side::Native, NO_KEY).stdout;
    let cases: [(&[&str], &str); 5] = [
        (
            &["time", "baseline", "pm_update", "12"],
            "[REDACTED] pm_update: 12 min (measured)\n",
        ),
        // The `error:` line of `cli.main` is one `say` text too.
        (
            &["time", "baseline", "inbox", "abc"],
            "error: time_[REDACTED]_inbox: invalid literal for int() with base 10: 'abc'\n",
        ),
        (
            &["work", "project", "list"],
            "no [REDACTED]s yet: careerbrew work [REDACTED] add <name>\n",
        ),
        (
            &["work", "project", "list", "--json"],
            "{\"projects\": []}\n",
        ),
        (
            &["work", "project", "add", "alpha", "--stale-after", "0"],
            "error: [REDACTED] must look like 7d or 2w, not '0'\n",
        ),
    ];
    for (args, line) in cases {
        assert!(same_env(&home, args, NO_KEY, true, "say-terms"), "{args:?}");
        assert_eq!(native(args), line, "{args:?}");
    }
    assert!(same_env(&home, &["checklist"], NO_KEY, true, "say-terms"));
    let list = native(&["checklist"]);
    assert!(
        list.starts_with("[REDACTED]: 0 of 6 done\n[ ] Connect a work tool: "),
        "{list}"
    );
    assert!(same_env(
        &home,
        &["telemetry", "status"],
        NO_KEY,
        true,
        "say-terms"
    ));
    let status = native(&["telemetry", "status"]);
    assert!(
        status.starts_with("[REDACTED]: off (DO_NOT_TRACK is set)\nconsent: yes since ")
            && status.ends_with(
                "\nsee exactly what would be sent: careerbrew [REDACTED] send --dry-run\n"
            ),
        "{status}"
    );
    assert!(same_env(
        &home,
        &["telemetry", "on"],
        NO_KEY,
        true,
        "say-terms"
    ));
    let on = native(&["telemetry", "on"]);
    assert!(
        on.starts_with("[REDACTED] on: careerbrew sends the event name, ")
            && on.ends_with("\nnote: [REDACTED] while DO_NOT_TRACK is set\n"),
        "{on}"
    );
    let projects = prepare_setup(&Setup {
        id: "say-projects",
        cli: PROJECTS,
        files: &[ZONE, SAY_TERMS],
    });
    let cases: [(&[&str], &str); 5] = [
        (&["work", "project", "rules", "beta"], "no [REDACTED]\n"),
        (
            &["work", "project", "rules", "beta", "--json"],
            "{\"rules\": \"\"}\n",
        ),
        (
            &["work", "project", "rules-set", "alpha", "--text", "New rule"],
            "[REDACTED] were not changed; rerun with --yes to confirm replacement\n",
        ),
        (
            &["work", "project", "archive", "nope"],
            "error: unknown [REDACTED] nope (fix: `careerbrew work [REDACTED] add nope`; have: [REDACTED], beta, prepper)\n",
        ),
        (
            &["work", "project", "add", "alpha"],
            "error: [REDACTED] [REDACTED] already exists (see `careerbrew work [REDACTED] show [REDACTED]`)\n",
        ),
    ];
    for (args, line) in cases {
        same(&projects, args, "say-projects");
        assert_eq!(
            observe(&projects, args, &Side::Native).stdout,
            line,
            "{args:?}"
        );
    }
}

/// Bets Python reads with no active one: killed, or a folder that is not
/// there.
const IDLE_BETS: (&str, &str) = (
    "indie/bets.yaml",
    "bets:\n  alpha:\n    path: /nonexistent/alpha\n    state: active\n  beta:\n    path: ''\n    state: killed\n",
);

#[test]
fn indie_review_matches_python() {
    strict(NOW);
    // Route key: "indie.review".
    let empty = prepare_setup(&Setup {
        id: "review-empty",
        cli: &[],
        files: &[],
    });
    for (args, label) in [
        (vec!["indie", "review", "--json"], "indie.review empty"),
        (
            vec!["indie", "review", "--json", "--weeks", "1"],
            "indie.review one week",
        ),
        (
            vec!["indie", "review", "--weeks", "26", "--json"],
            "indie.review 26 weeks",
        ),
    ] {
        same(&empty, &args, label);
    }
    let income = prepare_setup(&Setup {
        id: "review-income",
        cli: &[
            &[
                "indie",
                "goal",
                "--yes",
                "--monthly",
                "1000",
                "--by",
                "2027-06-30",
            ],
            &[
                "indie", "income", "--yes", "--month", "2026-10", "--amount", "250",
            ],
            &[
                "indie", "income", "--yes", "--month", "2026-09", "--amount", "333",
            ],
        ],
        files: &[IDLE_BETS],
    });
    same(
        &income,
        &["indie", "review", "--json", "--weeks", "3"],
        "indie.review goal",
    );
    let adapter = prepare_setup(&Setup {
        id: "review-adapter",
        cli: &[],
        files: &[
            PLAIN,
            ("settings.yaml", "indie_agent_time_command: synthetic-hours\n"),
            IDLE_BETS,
            (
                "indie/days.jsonl",
                "{\"id\": \"2026-11-19:alpha\", \"day\": \"2026-11-19\", \"bet\": \"alpha\", \"hours\": 1.5, \"asks\": 2, \"session\": \"\"}\n",
            ),
            (
                "indie/measures.jsonl",
                "{\"at\": \"2026-11-02T09:00:00+00:00\", \"bet\": \"alpha\", \"status\": \"KEEP\", \"value\": 12.0}\n",
            ),
        ],
    });
    same(
        &adapter,
        &["indie", "review", "--json"],
        "indie.review adapter",
    );
    // The text form ends with a run page; a second one in the same second
    // gets its write number.
    same(&adapter, &["indie", "review"], "indie.review page");
    same(
        &adapter,
        &["indie", "review", "--weeks", "1"],
        "indie.review second page",
    );
    let off = prepare_setup(&Setup {
        id: "review-pages-off",
        cli: &[],
        files: &[("settings.yaml", "run_pages: false\n")],
    });
    same(&off, &["indie", "review"], "indie.review step lines");
    let terms = prepare_setup(&Setup {
        id: "review-terms",
        cli: &[],
        files: &[("profile.yaml", "sensitive: [review, week]\n")],
    });
    same(&terms, &["indie", "review"], "indie.review with terms");
}

/// Two counted bets (`/usr` is a folder on every machine) and one killed.
const LIVE_BETS: (&str, &str) = (
    "indie/bets.yaml",
    "bets:\n  beta:\n    path: /usr\n    state: paused\n    kind: income\n    decided_readings: 1\n  alpha:\n    path: /usr\n    state: active\n  gone:\n    path: /usr\n    state: killed\n",
);
const LIVE_DAYS: (&str, &str) = (
    "indie/days.jsonl",
    "{\"id\": \"2026-11-19:alpha\", \"day\": \"2026-11-19\", \"bet\": \"alpha\", \"hours\": 0.1, \"asks\": 2, \"session\": \"\"}\n{\"id\": \"2026-11-18:beta\", \"day\": \"20261118\", \"bet\": \"beta\", \"hours\": 0.2, \"asks\": 1, \"session\": \"\"}\n{\"id\": \"2026-11-13:alpha\", \"day\": \"2026-11-13\", \"bet\": \"alpha\", \"hours\": 3.0, \"asks\": 0, \"session\": \"\"}\n{\"id\": \"x:gone\", \"day\": \"someday\", \"bet\": \"gone\", \"hours\": 1.0, \"asks\": 9, \"session\": \"\"}\n",
);
const LIVE_MEASURES: (&str, &str) = (
    "indie/measures.jsonl",
    "{\"at\": \"2026-11-02T09:00:00+00:00\", \"bet\": \"beta\", \"status\": \"KEEP\", \"value\": 12.0}\n{\"at\": \"2026-11-03T09:00:00+00:00\", \"bet\": \"beta\", \"status\": \"PIVOT\", \"value\": 1.0}\n{\"bet\": \"beta\", \"removed\": true}\n{\"at\": \"2026-11-05T09:00:00+00:00\", \"bet\": \"beta\", \"status\": \"PIVOT\", \"value\": 1.0}\n",
);

/// A `git` with a default branch and merged changes at fixed stamps, and an
/// hours command whose answer grows with the window.
const LIVE_GIT: &str = r#"case "$3" in
symbolic-ref) echo origin/main ;;
log) printf '2026-11-19T10:00:00+00:00\tfeat: one\n2026-11-13T09:00:00+00:00\tfix(cli): on a week edge\n2026-11-10T08:00:00-05:00\tperf!: three\n2026-11-01T10:00:00+00:00\tdocs: skipped\n2026-10-25T10:00:00+00:00\tfeat: early\n' ;;
*) exit 1 ;;
esac"#;
const LIVE_HOURS: &str = r#"echo "{\"toolMs\": $(( $2 * 1234567 ))}""#;

fn live_home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    let mut home = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    fake_tools(
        &mut home,
        &[("git", LIVE_GIT), ("synthetic-hours", LIVE_HOURS)],
    );
    home
}

// Intentional differences from Python (#3370). Run only the native command.
fn weekly_sample(weeks: &str, hours: Option<&str>) -> Value {
    strict("2026-11-20T12:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "weekly-sample",
        cli: &[],
        files: &[
            PLAIN,
            ZONE,
            (
                "indie/bets.yaml",
                "bets:\n  alpha:\n    path: /usr\n    state: active\n",
            ),
            (
                "indie/days.jsonl",
                r#"{"id":"2026-11-13:alpha","day":"2026-11-13","bet":"alpha","hours":2.0,"asks":0,"session":""}
"#,
            ),
        ],
    });
    let git = if let Some(script) = hours {
        std::fs::write(
            home.data.join("settings.yaml"),
            "timezone: Etc/UTC\nindie_agent_time_command: synthetic-hours {project} {days}\n",
        )
        .unwrap();
        fake_tools(&mut home, &[("synthetic-hours", script)]);
        "2026-11-19T18:00:00+00:00"
    } else {
        "2026-11-13T18:00:00+00:00"
    };
    let script = format!(
        r#"case "$3" in
symbolic-ref) echo origin/main ;;
log) printf '{git}\tfeat: export\n' ;;
*) exit 1 ;;
esac"#
    );
    fake_tools(&mut home, &[("git", &script)]);
    let mut cmd = std::process::Command::new(BIN);
    base(&mut cmd, &home);
    let done = cmd
        .args(["indie", "review", "--weeks", weeks, "--json"])
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    serde_json::from_slice(&done.stdout).unwrap()
}

#[test]
fn failed_hours_are_unknown_even_when_the_command_prints_zero() {
    for (script, want) in [
        (r#"echo '{"toolMs":0}'; exit 1"#, Value::Null),
        (r#"echo '{"toolMs":0}'"#, json!(0.0)),
        (r#"echo '{}'"#, Value::Null),
    ] {
        let review = weekly_sample("1", Some(script));
        let week = &review["weeks"][0];
        assert_eq!(week["outcomes"], 1);
        for key in ["agent_hours", "hours_per_outcome"] {
            assert_eq!(week.get(key), Some(&want), "{review}");
        }
    }
}

#[test]
fn a_delivery_on_the_last_afternoon_stays_with_its_hours() {
    let review = weekly_sample("2", None);
    let earlier = &review["weeks"][0];
    assert_eq!(earlier["week_ending"], "2026-11-13");
    assert_eq!(earlier["outcomes"], 1);
    assert_eq!(earlier["agent_hours"], 2.0);
    assert_eq!(earlier["hours_per_outcome"], 2.0);
    assert_eq!(review["weeks"][1]["outcomes"], 0);
}

#[test]
fn indie_review_of_live_bets_matches_python() {
    strict(NOW);
    let sessions = live_home(
        "review-bets",
        &[PLAIN, ZONE, LIVE_BETS, LIVE_DAYS, LIVE_MEASURES],
    );
    for (args, label) in [
        (vec!["indie", "review", "--json"], "indie.review bets"),
        (
            vec!["indie", "review", "--json", "--weeks", "1"],
            "indie.review bets one week",
        ),
        (vec!["indie", "review"], "indie.review bets page"),
    ] {
        same(&sessions, &args, label);
    }
    for (id, settings) in [
        (
            "review-hours",
            "timezone: Etc/UTC\nindie_agent_time_command: synthetic-hours {project} {days}\n",
        ),
        (
            "review-no-hours",
            "timezone: Etc/UTC\nindie_agent_time_command: synthetic-absent {project}\n",
        ),
        ("review-lines", "timezone: Etc/UTC\nrun_pages: false\n"),
    ] {
        let files = vec![
            PLAIN,
            ("settings.yaml", settings),
            LIVE_BETS,
            LIVE_DAYS,
            LIVE_MEASURES,
        ];
        let home = live_home(id, files.leak());
        same(&home, &["indie", "review", "--json"], id);
        same(&home, &["indie", "review"], id);
    }
}

#[test]
fn indie_review_refuses_what_it_cannot_prove() {
    strict(NOW);
    let typed = live_home(
        "review-day-word",
        &[
            PLAIN,
            ZONE,
            LIVE_BETS,
            (
                "indie/days.jsonl",
                "{\"id\": \"yesterday:alpha\", \"day\": \"yesterday\", \"bet\": \"alpha\", \"hours\": 1.0, \"asks\": 0, \"session\": \"\"}\n",
            ),
        ],
    );
    refused(
        &typed,
        &["indie", "review", "--json"],
        "indie.review a day that is not a date",
    );
    let corporate = prepare_setup(&Setup {
        id: "review-corporate",
        cli: &[],
        files: &[("machine.yaml", "role: corporate\n")],
    });
    let review: &[&str] = &["indie", "review", "--json"];
    assert!(
        assert_same(&corporate, review, true, "indie.review corporate"),
        "indie.review on a corporate machine handed over"
    );
}

#[test]
fn the_wave9_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = telemetry_home("tel-plant", YES, state(YES_TIME));
    let args = ["telemetry", "status"];
    let key = oracle::next_case();
    let python_side = oracle::answer(&key, oracle::start(&home, &args), || {
        oracle::result(&observe_env(&home, &args, &Side::Python, NO_KEY))
    });
    let mut native = observe_env(&home, &args, &Side::Native, NO_KEY);
    assert_eq!(oracle::result(&native), python_side);
    native.stdout.push('x');
    assert_ne!(
        oracle::result(&native),
        python_side,
        "the comparison must see a changed line"
    );
}

#[test]
fn route302_project_status() {
    strict(NOW);
    let home = shown_home(
        "project-status",
        r#"projects:
  current:
    created_at: '2026-01-10T10:30:00+00:00'
  paused:
    archived_at: '2026-03-12T11:00:00+00:00'
    status: inactive
    status_reason: waiting
    status_since: '2026-03-12'
  commitment:
    kind: promise
  training:
    kind: prep
"#,
    );
    for action in ["archive", "unarchive"] {
        same(
            &home,
            &["work", "project", action, "training"],
            "prep state",
        );
        same(
            &home,
            &["work", "project", action, "commitment"],
            "promise state",
        );
    }
    same(
        &home,
        &["work", "project", "archive", "training", "--force"],
        "forced prep archive",
    );
    for project in ["current", "paused", "missing", "commitment"] {
        same(
            &home,
            &["work", "project", "activate", project],
            "work.project.activate",
        );
        same(
            &home,
            &[
                "work",
                "project",
                "deactivate",
                project,
                "--reason",
                "  on hold  ",
            ],
            "work.project.deactivate",
        );
    }
    for reason in ["  ", "two\nlines"] {
        same(
            &home,
            &[
                "work",
                "project",
                "deactivate",
                "current",
                "--reason",
                reason,
            ],
            "invalid reason",
        );
    }
    same(
        &home,
        &[
            "work",
            "project",
            "deactivate",
            "training",
            "--reason",
            "pause",
        ],
        "prep gates",
    );
    let sealed = projects_home("encrypted-status");
    same(
        &sealed,
        &["work", "project", "deactivate", "alpha", "--reason", "hold"],
        "encrypted",
    );
}

#[test]
fn telemetry_status_and_on_obey_the_plugin_denial() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "telemetry-plugin-denied",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-policy-1249"]],
        files: files(vec![
            PLAIN,
            ("settings.yaml", YES),
            ("telemetry.json", state(YES_TIME)),
        ]),
    });
    for args in [&["telemetry", "status"], &["telemetry", "on"]] {
        same_env(&h, args, TRACK_NO_KEY, true, "plugin denies telemetry");
        let direct = observe_env(&h, args, &Side::Native, TRACK_NO_KEY);
        assert!(
            direct
                .stdout
                .contains("a plugin policy forbids telemetry on this machine"),
            "{direct:?}"
        );
    }
}

#[test]
fn plugin_business_grant_displays_signals_and_project_views() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "rust24-business-grant",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[
            ZONE,
            PLAIN,
            ("work/projects.yaml", "projects:\n  alpha:\n    title: Synthetic project\n    standing_rules: Synthetic standing rule\n    sources: []\n    tasks: []\n"),
            ("day/pm-edits.jsonl", PM_EDITS),
        ],
    });
    for args in [
        &["signals"][..],
        &["signals", "--json"],
        &["signals", "reset", "cut", "Alpha"],
    ] {
        same(
            &home,
            args,
            "signals with an explicit business reading grant",
        );
    }
    for args in [
        &["work", "project", "list"][..],
        &["work", "project", "list", "--json"],
        &["work", "project", "rules", "alpha"],
        &["work", "project", "rules", "alpha", "--json"],
        &["work", "project", "show", "alpha"],
        &["work", "project", "sync"],
    ] {
        if args == ["work", "project", "sync"] {
            same(&home, args, "project view with a business reading grant");
            continue;
        }
        let (seen, _) = compare_live(&home, args, true, "business reading grant");
        assert_eq!(seen.code, Some(0));
        let expected = if args == ["work", "project", "list"] {
            "alpha"
        } else {
            "Synthetic"
        };
        assert!(seen.stdout.contains(expected), "{seen:?}");
    }
}

#[test]
fn a_plugin_without_a_business_grant_keeps_pm_signal_labels_hidden() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "signals-plugin-restricted",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[ZONE, PLAIN, ("day/pm-edits.jsonl", PM_EDITS)],
    });
    let args = ["signals", "--json"];
    same(&home, &args, "PM signals with restricted plugin policy");
    let got = observe(&home, &args, &Side::Native);
    assert!(got.stdout.contains("(hidden)"));
    assert!(!got.stdout.contains("Alpha"));
}

#[test]
fn plugin_resources_count_for_drill_progress_and_the_checklist() {
    strict(NOW);
    let home = checkout_home(&Setup {
        id: "rust24-plugin-resources",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[ZONE, PLAIN],
    });
    same(
        &home,
        &["drill", "progress"],
        "drill.progress with plugin knowledge",
    );
    // The plugin lists one evidence source, so "Connect a work tool" is done.
    same(
        &home,
        &["checklist"],
        "checklist with plugin evidence sources",
    );
}

/// Python's `sum` corrects rounding errors and a plain sum does not. Two huge
/// synthetic run times that cancel out show the difference: the exact total is
/// 33.0 minutes, and a plain sum gives 34.0.
#[test]
fn metrics_time_saved_sums_as_python_does() {
    strict(NOW);
    let rows = |stamps: [&str; 3]| {
        format!(
            "{{\"event\": \"cli.run\", \"status\": \"ok\", \"saves\": \"day_log\", \"ms\": -5.7e20, \"ts\": \"{}\"}}\n{{\"event\": \"cli.run\", \"status\": \"ok\", \"saves\": \"pm_update\", \"ms\": 120000, \"ts\": \"{}\"}}\n{{\"event\": \"cli.run\", \"status\": \"ok\", \"saves\": \"standup\", \"ms\": 5.7e20, \"ts\": \"{}\"}}\n",
            stamps[0], stamps[1], stamps[2]
        )
    };
    // One week sums its actions; three weeks sum the week totals.
    for (id, stamps) in [
        ("time-saved-one-week", ["2026-11-17T10:00:00Z"; 3]),
        (
            "time-saved-three-weeks",
            [
                "2026-11-03T10:00:00Z",
                "2026-11-10T10:00:00Z",
                "2026-11-17T10:00:00Z",
            ],
        ),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[ZONE, PLAIN],
        });
        plant(&home, "logs/events.jsonl", &rows(stamps));
        let args = ["metrics", "time-saved", "--json"];
        same(&home, &args, id);
        let native = observe(&home, &args, &Side::Native);
        assert!(
            native.stdout.contains("\"minutes_saved_total\": 33.0"),
            "{id}: {}",
            native.stdout
        );
    }
}

#[test]
fn project_requirements_match_python() {
    strict(NOW);
    let fresh = prepare_setup(&Setup {
        id: "requirements-new",
        cli: &[&["init"], &["work", "project", "add", "billing"]],
        files: &[ZONE],
    });
    let (first, _) = compare_live(
        &fresh,
        &["work", "project", "prd", "billing", "--slot", "2"],
        true,
        "first outline",
    );
    assert_eq!(first.code, Some(0));
    assert!(first.stdout.contains("prd-billing.md"));
    let file = fresh.data.join("out/prd-billing.md");
    let doc = std::fs::read_to_string(&file).unwrap();
    plant(&fresh, "out/prd-billing.md", &doc);
    let (empty, _) = compare_live(
        &fresh,
        &[
            "work",
            "project",
            "prd",
            "billing",
            "--check",
            file.to_str().unwrap(),
        ],
        true,
        "unfinished first outline",
    );
    assert_eq!(empty.code, Some(1));
    assert!(empty.stdout.contains("prd check:"));
    // Intentional difference from the recorded Python (#3070): a number in
    // the plan slot is the person's text and stays.
    let blank = ["work", "project", "prd", "billing"];
    replay_case(&fresh, &blank, "blank plan slot");
    let kept = observe(&fresh, &blank, &Side::Native);
    assert!(kept.stdout.starts_with("kept "), "{}", kept.stdout);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), doc);
    let home = prepare_setup(&Setup {
        id: "requirements",
        cli: &[
            &["work", "project", "add", "billing"],
            &["work", "project", "source", "billing", "tracker", "PROJ-1"],
        ],
        files: &[ZONE, PLAIN],
    });
    let rel = "out/prd-billing.md";
    let path = home.data.join(rel);
    let path = path.to_str().unwrap();
    let write = ["work", "project", "prd", "billing", "--slot", "4"];
    let (written, _) = compare_live(&home, &write, true, "requirements outline");
    assert_eq!(written.code, Some(0));
    assert!(written.stdout.contains("prd-billing.md"));
    let doc = std::fs::read_to_string(path).unwrap();
    assert!(doc.contains("Plan slot: 4 dev weeks"));
    assert!(doc.contains("| S1 | primary | PROJ-1 | TODO |"));
    assert!(!careerbrew_learn::prd::check(&doc).is_empty());
    plant(&home, rel, &doc);
    let check = |file: &str| {
        compare_live(
            &home,
            &["work", "project", "prd", "billing", "--check", file],
            true,
            "requirements check",
        )
        .0
    };
    let bad = check(path);
    assert_eq!(bad.code, Some(1));
    assert!(bad.stdout.contains("prd check:"));
    let good = check("skills/careerbrew-project-explainer/references/example-prd.md");
    assert_eq!(good.code, Some(0));
    assert!(good.stdout.contains("prd check: pass"));

    let many = prepare_setup(&Setup {
        id: "requirements-source-order",
        cli: &[
            &["work", "project", "add", "billing"],
            &["work", "project", "source", "billing", "tracker", "PROJ-1"],
            &["work", "project", "source", "billing", "tracker", "PROJ-2"],
        ],
        files: &[ZONE, PLAIN],
    });
    same(&many, &write, "requirements with multiple sources");
    let document = std::fs::read_to_string(many.data.join(rel)).unwrap();
    assert!(document.contains("| S1 | primary | PROJ-1 | TODO |\n| S2 | primary | PROJ-2 | TODO |"));
}

fn skill_file(name: &str) -> String {
    std::fs::read_to_string(
        repo()
            .join("skills/careerbrew-project-explainer")
            .join(name),
    )
    .unwrap()
}

#[test]
fn project_explainer_stays_in_core_and_uses_public_examples() {
    let skill = skill_file("SKILL.md");
    let description = skill
        .strip_prefix("---\nname: careerbrew-project-explainer\ndescription: ")
        .unwrap();
    let (line, _) = description.split_once("\n---\n").unwrap();
    assert!(!line.contains('\n') && line.split_once("Use when").unwrap().1.contains("Don't use"));
    for mode in ["## Base", "## Deep mode", "## PRD rules"] {
        assert!(skill.contains(mode));
    }
    let learn =
        std::fs::read_to_string(repo().join("skills/careerbrew-learn-project/SKILL.md")).unwrap();
    assert!(learn.contains("project-explainer"));
    let allowed = [
        "example.com",
        "github.com",
        "lucid.co",
        "matklad.github.io",
        "www.diataxis.fr",
        "learn.chatgpt.com",
        "www.computingatschool.org.uk",
        "platform.claude.com",
        "www.construx.com",
    ];
    let mut folders = vec![repo().join("skills/careerbrew-project-explainer")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|ext| ext == "md") {
                let text = std::fs::read_to_string(&path).unwrap();
                for prefix in ["http://", "https://"] {
                    for (start, _) in text.match_indices(prefix) {
                        let host = text[start + prefix.len()..]
                            .split(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '.' | '-'))
                            .next()
                            .unwrap();
                        assert!(
                            host.is_empty()
                                || allowed.contains(&host)
                                || host.ends_with(".example.com"),
                            "{path:?} has an unexpected host"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn deep_explanation_requires_a_command() {
    use careerbrew_learn::explain::check;
    let example = skill_file("references/example-careerbrew.md");
    let heading = "## Invariants and boundaries";
    let run = "## How it runs\n\n- Start everything with `uv run careerbrew`: it starts the watcher and the web app [S1].\n\n";
    let deep = example.replace(heading, &format!("{run}{heading}"));
    assert!(check(&example, false, false, &[]).is_empty());
    assert!(check(&deep, false, true, &[]).is_empty());
    assert!(check(&example, false, true, &[])
        .iter()
        .any(|p| p.contains("How it runs") && p.contains("headings")));
    let vague = deep.replace("with `uv run careerbrew`", "with the start command");
    assert!(check(&vague, false, true, &[])
        .iter()
        .any(|p| p.contains("How it runs: name the command")));
}

#[test]
fn requirements_need_estimates_decisions_and_sources() {
    use careerbrew_learn::prd::check;
    let doc = skill_file("references/example-prd.md");
    assert!(check(&doc).is_empty());
    let missing = doc
        .replace("## Requirements", "## Asks")
        .replace("## Decisions", "## Choices");
    assert!(check(&missing)
        .iter()
        .any(|p| p.contains("headings must be")
            && p.contains("Requirements")
            && p.contains("Decisions")));
    let expect = |text: String, reason: &str| {
        let problems = check(&text);
        assert!(
            problems.iter().any(|p| p.contains(reason)),
            "{reason} in {problems:?}"
        );
    };
    expect(
        doc.replace(
            "| decided | the owner | 2026-10-27 | [S1] |\n| Estimates",
            "| maybe | the owner | 2026-10-27 | [S1] |\n| Estimates",
        ),
        "Decisions: State must be decided or proposed",
    );
    expect(
        doc.replace(
            "| Decision | State | Who | When | Source |",
            "| Decision | State | Owner | When | Source |",
        ),
        "Decisions: the table needs State, Who, and When columns",
    );
    for unit in ["3 days", "2 sprints", "5 points", "40 hours", "2 weeks"] {
        expect(
            doc.replace("| 0.5 dev weeks |", &format!("| {unit} |")),
            "R1: estimate in dev weeks",
        );
    }
    expect(doc.replace("Plan slot: 1 dev week [S1]\n", ""), "Plan slot");
    expect(
        doc.replace("Plan slot: 1 dev week", "Plan slot: 1 sprint"),
        "Plan slot",
    );
    let (before, after) = doc.split_once("## Pushback\n\n").unwrap();
    let no_pushback = format!("{before}## {}", after.split_once("\n\n## ").unwrap().1);
    expect(
        no_pushback.clone(),
        "Pushback: the requirements need 2.5 dev weeks but the plan slot is 1 dev week",
    );
    assert!(
        check(&no_pushback.replace("Plan slot: 1 dev week", "Plan slot: 3 dev weeks")).is_empty()
    );
    let gap = doc
        .lines()
        .find(|line| line.starts_with("- The requirements add up"))
        .unwrap();
    expect(
        doc.replace(gap, "- The plan is too big: cut something [S1]."),
        "Pushback: name the gap",
    );
    expect(
        doc.replace("Who: the owner", "ask around"),
        "Open questions: each question names who can answer",
    );
    expect(
        doc.replace(
            "| Cut R2 when the slot stays 1 dev week | proposed | the owner | 2026-10-27 | [S1] |",
            "| Cut R2 when the slot stays 1 dev week | proposed | the owner | 2026-10-27 | |",
        ),
        "no citation",
    );
    expect(doc.replace(" [S2]", " [S1]"), "S2: unused");
}

#[test]
fn unsupported_documents_and_outlines_reach_python_without_a_native_write() {
    use std::{fs, os::unix::fs::symlink};
    strict(NOW);
    for case in [
        "checked",
        "ref-control",
        "out-link",
        "out-directory",
        "cr",
        "vertical-tab",
        "form-feed",
        "separator",
        "escape",
        "doc-link",
        "explain-control",
        "explain-inside",
        "explain-link",
        "explain-short",
    ] {
        let home = prepare_setup(&Setup {
            id: case,
            cli: &[&["work", "project", "add", "alpha"]],
            files: &[ZONE, PLAIN],
        });
        {
            let root = &home.data;
            let doc = root.join("draft.md");
            let out = root.join("out");
            match case {
                "checked" | "ref-control" => {
                    let (reference, checked) = if case == "checked" {
                        ("PROJ-1", "'2026-11-01T10:00:00+00:00'")
                    } else {
                        ("PROJ-\\t1", "null")
                    };
                    fs::write(root.join("work/projects.yaml"),format!(
                            "projects:\n  alpha:\n    tasks: []\n    sources:\n    - kind: tracker\n      ref: \"{reference}\"\n      checked_at: {checked}\n"
                        )).unwrap();
                }
                "out-link" => {
                    if out.exists() {
                        fs::rename(&out, root.join("export")).unwrap();
                    } else {
                        fs::create_dir(root.join("export")).unwrap();
                    }
                    symlink("export", out).unwrap();
                }
                "out-directory" => fs::create_dir_all(out.join("prd-alpha.md")).unwrap(),
                "doc-link" | "explain-link" => {
                    fs::write(root.join("real.md"), "## Problem\n- TODO\n").unwrap();
                    symlink("real.md", doc).unwrap();
                }
                _ => {
                    let split = match case {
                        "cr" => "\r\n",
                        "vertical-tab" => "\x0b",
                        "form-feed" => "\x0c",
                        "separator" => "\x1e",
                        "escape" => "\x1b",
                        "explain-inside" | "explain-short" => "\n",
                        "explain-control" => "\x0c",
                        _ => unreachable!(),
                    };
                    fs::write(doc, format!("## Problem{split}- TODO\n")).unwrap();
                }
            }
        }
        keep(&home);
        let inside = home.data.join("draft.md");
        let command = if case.starts_with("explain") {
            "explain"
        } else {
            "prd"
        };
        let mut args = vec!["work", "project", command, "alpha"];
        match case {
            "checked" | "ref-control" | "out-link" | "out-directory" => {}
            "explain-control" => {
                let path = home._dir.path().join("outside.md");
                std::fs::write(&path, "## Problem\x0c- TODO\n").unwrap();
                let args = [
                    "work",
                    "project",
                    "explain",
                    "alpha",
                    "--check",
                    path.to_str().unwrap(),
                    "--deep",
                ];
                refused(&home, &args, case);
                continue;
            }
            _ => args.extend(["--check", inside.to_str().unwrap()]),
        }
        if case == "explain-short" {
            args.push("--short");
        }
        if matches!(
            case,
            "checked" | "explain-inside" | "explain-short" | "explain-link"
        ) {
            same(&home, &args, case);
        } else {
            assert_refused_unwritten(&home, &args, case);
            refused(&home, &args, case);
        }
    }
}

#[test]
fn project_prd_formats_small_and_rounded_slots_like_python() {
    strict(NOW);
    let home = shown_home(
        "prd-slot-format",
        "projects: {alpha: {sources: [], tasks: []}}",
    );
    for (slot, shown) in [
        ("0.00001", "1e-05"),
        ("1e-5", "1e-05"),
        ("0.00009999996", "0.0001"),
        ("1.2345678", "1.23457"),
    ] {
        let args = ["work", "project", "prd", "alpha", "--slot", slot];
        let (seen, _) = compare_live(&home, &args, true, slot);
        assert_eq!(seen.code, Some(0));
        let text = std::fs::read_to_string(home.data.join("out/prd-alpha.md")).unwrap();
        assert!(
            text.contains(&format!("Plan slot: {shown} dev weeks")),
            "{text}"
        );
    }
}

#[test]
fn checking_a_sealed_document_reads_the_plaintext_only_through_the_store() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sealed-requirements",
        cli: &[],
        files: &[ZONE],
    });
    {
        let doc = skill_file("references/example-prd.md");
        let key = careerbrew_vault::synthetic::key_for_data(
            &home.data,
            std::path::Path::new(&home.key),
            true,
        )
        .unwrap();
        let bytes = careerbrew_vault::seal(&key, doc.as_bytes()).unwrap();
        std::fs::write(home.data.join("draft.md"), bytes).unwrap();
    }
    keep(&home);
    let file = home.data.join("draft.md");
    let command = [
        "work",
        "project",
        "prd",
        "alpha",
        "--check",
        file.to_str().unwrap(),
    ];
    let (answer, _) = compare_live(&home, &command, true, "sealed requirements");
    assert_eq!(answer.code, Some(0));
    assert!(answer.stdout.contains("prd check: pass"));
    assert!(std::fs::read(file)
        .unwrap()
        .starts_with(careerbrew_vault::MAGIC));
}

#[test]
fn an_update_waiting_for_the_lock_uses_the_commit_time() {
    use std::{
        process::{Command, Stdio},
        time::Duration,
    };
    use wait_timeout::ChildExt;
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "queued-update",
        cli: &[&["work", "project", "add", "alpha"]],
        files: &[ZONE, PLAIN],
    });
    let lock =
        careerbrew_vault::lock::acquire_exact(&home.data.join("work/.projects.yaml.lock")).unwrap();
    let mut cmd = Command::new(BIN);
    base(&mut cmd, &home);
    let mut child = cmd
        .env_remove("CAREERBREW_NOW")
        .args(["work", "project", "update", "alpha", "team", "Ready"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // The saved stamp has one-second resolution. Hold the writer across a tick.
    std::thread::sleep(Duration::from_millis(1100));
    let released = chrono::Utc::now().timestamp();
    drop(lock);
    if child
        .wait_timeout(Duration::from_secs(20))
        .unwrap()
        .is_none()
    {
        let _ = child.kill();
        let _ = child.wait();
        panic!("project update still waiting after release");
    }
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success(), "{result:?}");
    let saved = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
    let saved = careerbrew_setup::value::yaml_read(&saved).unwrap();
    let at = saved["projects"]["alpha"]["updates"][0]["at"]
        .as_str()
        .unwrap();
    assert!(
        chrono::DateTime::parse_from_rfc3339(at)
            .unwrap()
            .timestamp()
            >= released
    );
    assert!(String::from_utf8(result.stdout).unwrap().contains(at));
}

#[test]
fn day_inbox_on_a_terminal_matches_python() {
    strict(NOW);
    let home = checkout_home(&Setup {
        id: "inbox-tty",
        cli: &[],
        files: &[ZONE, PLAIN, ("sensitive-terms.txt", "zeta\n")],
    });
    assert_same_tty(&home, &["day", "inbox"], "a goal suggestion");
    assert_same_tty(&home, &["day", "inbox", "--group", "none"], "no such group");
}

#[test]
fn work_project_reads_on_a_latin_terminal_stay_with_python() {
    strict(NOW);
    let mut shown = shown_home("show-tty-latin", SHOWN);
    with_env(&mut shown, "LC_ALL", "en_US.ISO8859-1");
    native_tty_refusal(&shown, &["work", "project", "show", "alpha"], "show");
    let mut synced = projects_home("sync-tty-latin");
    with_env(&mut synced, "LC_ALL", "en_US.ISO8859-1");
    native_tty_refusal(&synced, &["work", "project", "sync"], "sync");
}

#[test]
fn both_terminal_descriptors_close_on_exec() {
    use std::os::fd::AsRawFd;

    let (reader, writer) = terminal_pair();
    for file in [reader, writer] {
        // SAFETY: file owns the descriptor throughout the call.
        let flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFD) };
        assert!(flags >= 0);
        assert_ne!(flags & libc::FD_CLOEXEC, 0);
    }
}

#[test]
#[should_panic(expected = "terminal read failed")]
fn terminal_reader_rejects_other_errors() {
    // Reading a directory fails with EISDIR, not terminal hangup.
    read_terminal(&mut std::fs::File::open(".").unwrap());
}

#[test]
fn nonblocking_terminal_keeps_output_across_would_block() {
    use std::fs::File;
    use std::io::{self, Read, Write};
    use std::os::fd::{AsRawFd, RawFd};

    // Write only after a real empty read, regardless of scheduling. Start no
    // program: the sealed replay did not find printf.
    struct DelayedWriter {
        reader: File,
        writer: Option<File>,
        text: Option<&'static str>,
    }
    impl AsRawFd for DelayedWriter {
        fn as_raw_fd(&self) -> RawFd {
            self.reader.as_raw_fd()
        }
    }
    impl Read for DelayedWriter {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let result = self.reader.read(buf);
            if matches!(&result, Err(e) if e.kind() == io::ErrorKind::WouldBlock) {
                // Close only on the next empty read: a Mac drops output
                // that is unread at the close.
                if let Some(text) = self.text.take() {
                    self.writer.as_mut().unwrap().write_all(text.as_bytes())?;
                } else {
                    self.writer = None;
                }
            }
            result
        }
    }

    let (reader, mut writer) = terminal_pair();
    let fd = reader.as_raw_fd();
    // SAFETY: the reader owns this descriptor for both calls.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        assert!(flags >= 0);
        assert_eq!(libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK), 0);
    }
    writer.write_all(b"before: ").unwrap();
    let mut terminal = DelayedWriter {
        reader,
        writer: Some(writer),
        text: Some("café"),
    };
    assert_eq!(read_terminal(&mut terminal), "before: café");
}

#[test]
fn work_project_show_prints_any_language_on_a_terminal() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "show-tty-language",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("sensitive-terms.txt", "zeta\n"),
            (
                "work/projects.yaml",
                "projects:\n  alpha:\n    title: Synthetic zeta title – café\n    sources:\n    - kind: repo\n      ref: example/synthetic\n      checked_at: '2026-11-19T09:00:00+00:00'\n      status: résumé note\n    tasks:\n    - t1\n",
            ),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t1\n  title: Synthetic task — naïve\n  status: open\n",
            ),
        ],
    });
    assert_same_tty(&home, &["work", "project", "show", "alpha"], "any language");
}

/// Four proposed tasks: three share a reason and form a group (one of the
/// reasons differs by a tab), and one stands alone with links.
const GROUPED_TASKS: &str = "tasks:
- id: t1
  title: Synthetic zeta one
  status: proposed
  source: agent
  why: Synthetic reason
- id: t2
  title: Synthetic two
  status: proposed
  source: agent
  why: \"Synthetic\\treason\"
- id: t3
  title: Synthetic three
  status: proposed
  source: agent
  why: Synthetic reason
- id: t4
  title: Synthetic linked task
  status: proposed
  source: agent
  why: Synthetic zeta other reason
  links:
  - label: Synthetic zeta page
    url: https://example.com/synthetic
  - label: https://example.com/bare
    url: https://example.com/bare
";

#[test]
fn day_inbox_with_linked_and_grouped_tasks_matches_python() {
    strict(NOW);
    let home = checkout_home(&Setup {
        id: "inbox-groups",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("sensitive-terms.txt", "zeta\n"),
            ("work/tasks.yaml", GROUPED_TASKS),
        ],
    });
    same(&home, &["day", "inbox"], "day.inbox with a group");
    assert_same_tty(&home, &["day", "inbox"], "a group on a terminal");
    let shown = observe(&home, &["day", "inbox"], &Side::Native).stdout;
    let group = shown
        .split_whitespace()
        .find(|word| word.starts_with("grp-"))
        .expect("a group line");
    same(&home, &["day", "inbox", "--group", group], "one group");
    assert_same_tty(
        &home,
        &["day", "inbox", "--group", group],
        "one group on a terminal",
    );
}

#[test]
fn a_made_up_link_label_leaves_out_the_query() {
    strict(NOW);
    let home = checkout_home(&Setup {
        id: "inbox-link-query",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "sensitive-terms.txt",
                "https://example.com/page?key=synthzeta\n",
            ),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t1\n  title: Synthetic linked task\n  status: proposed\n  source: agent\n  why: Synthetic reason\n  links:\n  - url: https://example.com/page?key=synthzeta\n",
            ),
        ],
    });
    assert_same_tty(&home, &["day", "inbox"], "a link with a query");
}

#[test]
fn day_inbox_with_a_port_in_a_task_link_matches_python() {
    strict(NOW);
    let home = checkout_home(&Setup {
        id: "inbox-link-port",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("day/inbox.json", "{\"items\": []}"),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t1\n  title: Synthetic linked task\n  status: proposed\n  source: agent\n  why: Synthetic reason\n  links:\n  - url: https://example.com:8080/page\n",
            ),
        ],
    });
    assert_same(&home, &["day", "inbox"], true, "a link with a port");
}

/// Saved the way careerbrew writes it: an open, a done, a dropped and a
/// dismissed task give no suggestion on a day with no results.
const INBOX_TASKS: &str = "tasks:
- id: t1
  title: Synthetic open task
  status: open
- id: t2
  title: Synthetic zeta task
- id: t3
  title: Synthetic done task
  status: done
- id: t4
  title: Synthetic dismissed task
  status: dismissed
- id: t5
  title: Synthetic mapped task
  competencies:
  - delivery
- id: t6
  title: Synthetic unmapped task six
  competencies: []
  source: user
- id: t7
  title: Synthetic unmapped task seven
- id: t8
  title: Synthetic unmapped task eight
- id: t9
  title: Synthetic unmapped task nine
- id: t10
  title: Synthetic unmapped task over the budget
";

#[test]
fn day_inbox_with_an_open_task_matches_python() {
    strict(NOW);
    let home = checkout_home(&Setup {
        id: "inbox-open-task",
        cli: &[],
        files: &[ZONE, PLAIN, ("work/tasks.yaml", INBOX_TASKS)],
    });
    same(&home, &["day", "inbox"], "day.inbox with open tasks");
    assert_same_tty(&home, &["day", "inbox"], "open tasks on a terminal");
}

const FOUR_TASKS: &str = "tasks:
- id: t1
  title: Synthetic first task
- id: t2
  title: Synthetic second task
- id: t3
  title: Synthetic third task
- id: t4
  title: Synthetic fourth task
";

/// Writes the four tasks and a fifth, as an `add` between two refreshes.
fn add_a_fifth_task(home: &Home) {
    let tasks = format!("{FOUR_TASKS}- id: t5\n  title: Synthetic fifth task\n");
    std::fs::write(home._dir.path().join("snap/data/work/tasks.yaml"), tasks).unwrap();
}

/// Three dismissed competency questions mute the kind: both programs keep
/// the fourth question and ask nothing new.
#[test]
fn day_inbox_after_dismissed_questions_matches_python() {
    strict(NOW);
    let files = &[ZONE, PLAIN, ("work/tasks.yaml", FOUR_TASKS)];
    let fifth = "competency-16fd8d12";
    // Without a decision, the native inbox asks the fifth question too.
    let open = checkout_home(&Setup {
        id: "inbox-questions-open",
        cli: &[&["day", "inbox"]],
        files,
    });
    add_a_fifth_task(&open);
    same(&open, &["day", "inbox"], "day.inbox with a fifth question");
    assert!(observe(&open, &["day", "inbox"], &Side::Native)
        .stdout
        .contains(fifth));
    let muted = checkout_home(&Setup {
        id: "inbox-questions-muted",
        cli: &[
            &["day", "inbox"],
            &["day", "dismiss", "competency-06b97753"],
            &["day", "dismiss", "competency-b7570a0e"],
            &["day", "dismiss", "competency-0ecc731e"],
        ],
        files,
    });
    add_a_fifth_task(&muted);
    same(
        &muted,
        &["day", "inbox"],
        "day.inbox after three dismissals",
    );
    let native = observe(&muted, &["day", "inbox"], &Side::Native).stdout;
    assert!(native.contains("competency-7c2b4931"), "{native}");
    assert!(!native.contains(fifth), "{native}");
}

#[test]
fn project_import_reads_recorded_sheets_with_the_same_merge_path() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "sheet-import",
        cli: &[&["work", "project", "add", "synthetic-project"]],
        files: &[ZONE],
    });
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        repo().join("tests/fixtures/http").to_str().unwrap(),
    );
    same(
        &home,
        &[
            "work",
            "project",
            "import",
            "https://docs.google.com/spreadsheets/d/abc/edit",
        ],
        "recorded sheet import writes the same project",
    );
    for link in [
        "https://docs.google.com/spreadsheets/d/sheet-cutline-q4/edit",
        "https://docs.google.com/spreadsheets/d/sheet-private/edit",
    ] {
        same(
            &home,
            &["work", "project", "import", link, "--dry-run"],
            "recorded sheet preview",
        );
    }
}

#[test]
fn a_repeated_separator_keeps_project_import_inside_the_home_directory() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sheet-home-path",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    std::fs::write(home.home.join("review.csv"), "name\nsynthetic-project\n").unwrap();
    keep(&home);
    same(
        &home,
        &["work", "project", "import", "~//review.csv", "--dry-run"],
        "a repeated separator after the home prefix",
    );
}

#[test]
fn a_capitalized_github_scheme_matches_the_saved_reference() {
    strict(NOW);
    let home = shown_home(
        "capitalized-ref",
        "projects:\n  alpha:\n    sources:\n    - {kind: url, ref: 'https://github.com/example/synthetic/pull/7', checked_at: null, status: ''}\n",
    );
    let alias = "HTTPS://github.com/example/synthetic/pull/7?view=1";
    let (checked, _) = compare_live(
        &home,
        &[
            "work", "project", "check", "alpha", alias, "--status", "reviewed",
        ],
        true,
        "check a GitHub alias",
    );
    assert_eq!(checked.code, Some(0));
    let (seen, _) = compare_live(
        &home,
        &["work", "project", "reference", "alpha", alias],
        true,
        "capitalized GitHub scheme",
    );
    assert_eq!(seen.code, Some(0));
    assert!(
        std::fs::read_to_string(home.data.join("work/projects.yaml"))
            .unwrap()
            .contains("reference: true")
    );
}

#[test]
fn an_ambiguous_source_check_preserves_both_records() {
    strict(NOW);
    let home = shown_home(
        "ambiguous-source-check",
        "projects:\n  alpha:\n    sources:\n    - {kind: url, ref: 'https://example.com/browse/DEMO-1'}\n    - {kind: tracker, ref: DEMO-1}\n",
    );
    let path = home.data.join("work/projects.yaml");
    let before = std::fs::read(&path).unwrap();
    let args = [
        "work",
        "project",
        "check",
        "alpha",
        "https://example.com/browse/DEMO-1 ",
    ];
    let (seen, _) = compare_live(&home, &args, true, "ambiguous source check");
    assert_eq!(seen.code, Some(2));
    assert!(seen.stdout.contains("multiple source kinds"));
    assert_eq!(std::fs::read(path).unwrap(), before);
}

#[test]
fn a_quiet_project_can_extend_or_resume_without_changing_its_generation() {
    strict(NOW);
    let home = shown_home(
        "quiet-edit",
        "projects:\n  alpha:\n    sources: []\n    quiet_until: '2026-12-01'\n    quiet_generation: ffffffffffffffffffffffffffffffff\n",
    );
    let args = |date| ["work", "project", "set", "alpha", "--quiet-until", date];
    same_but_quiet_date(&home, &args("2026-12-04"), "2026-12-04");
    same(&home, &args("none"), "none");
}

#[test]
fn granted_project_show_keeps_a_multiline_next_task_title() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "multiline-granted-task",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[
            PLAIN,
            ZONE,
            ("work/projects.yaml", "projects: {alpha: {sources: [], tasks: [t001]}}\n"),
            ("work/tasks.yaml", "tasks:\n- id: t001\n  title: |-\n    First synthetic line\n    Second synthetic line\n"),
        ],
    });
    let (seen, _) = compare_live(
        &home,
        &["work", "project", "show", "alpha"],
        true,
        "multiline linked task",
    );
    assert!(seen
        .stdout
        .contains("First synthetic line\nSecond synthetic line"));
}

#[test]
fn project_paths_resolve_home_aliases_and_existing_symlink_folders() {
    use std::os::unix::fs::symlink;
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "project-path-alias",
        cli: &[],
        files: &[PLAIN, ZONE],
    });
    {
        let actual = home.home.join("actual");
        std::fs::create_dir(&actual).unwrap();
        symlink(&actual, home.home.join("alias")).unwrap();
        let note = actual.join("notes.md");
        std::fs::write(&note, "Synthetic notes\n").unwrap();
        std::fs::create_dir_all(home.data.join("work")).unwrap();
        std::fs::write(
            home.data.join("work/projects.yaml"),
            format!(
                "projects:\n  alpha:\n    sources:\n    - {{kind: doc, ref: '{}'}}\n",
                note.display()
            ),
        )
        .unwrap();
    }
    keep(&home);
    same(
        &home,
        &["work", "project", "reference", "alpha", "~/alias/notes.md"],
        "same document through a home alias",
    );
    same(
        &home,
        &["work", "project", "memory", "alpha", "~/alias"],
        "research log through a symlink folder",
    );
    same(
        &home,
        &["work", "project", "memory", "alpha", "~/actual/../actual/"],
        "research log through a parent-directory component",
    );
    assert!(home.home.join("actual/alpha-research-log.md").is_file());
}

/// Sets one data file to 2026-11-20 08:00 UTC, live and in the snapshot.
/// `cp -Rp` keeps the time, so every run sees it.
fn date_file(home: &Home, rel: &str) {
    let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_795_161_600);
    let live = home.home.parent().unwrap();
    for root in [live.to_path_buf(), live.with_file_name("snap")] {
        std::fs::File::options()
            .write(true)
            .open(root.join("data").join(rel))
            .unwrap()
            .set_modified(at)
            .unwrap();
    }
}

#[test]
fn project_since_compares_local_file_times_without_stamping() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "since-local-times",
        cli: &[],
        files: &[
            PLAIN,
            ZONE,
            ("new.md", "Synthetic notes\n"),
            ("old.md", "Synthetic notes\n"),
            (
                "work/projects.yaml",
                "projects:\n  alpha:\n    sources:\n    - {kind: doc, ref: new.md, checked_at: '2020-01-01T00:00:00+00:00'}\n    - {kind: memory, ref: old.md, checked_at: '2099-01-01T00:00:00+00:00'}\n",
            ),
        ],
    });
    // The answers depend on the file times: give both files a fixed one.
    for name in ["new.md", "old.md"] {
        date_file(&home, name);
    }
    let (seen, _) = compare_live(
        &home,
        &["work", "project", "check", "alpha", "--since"],
        true,
        "local file change times",
    );
    assert!(seen.stdout.contains("read these 1 of 2"), "{seen:?}");
}

#[test]
fn a_new_quiet_project_matches_python_except_for_the_generated_id() {
    strict(NOW);
    let home = shown_home("quiet-start", "projects: {alpha: {sources: []}}");
    let args = [
        "work",
        "project",
        "set",
        "alpha",
        "--quiet-until",
        "2026-12-04",
    ];
    let observe_quiet = |side: &Side| {
        let seen = observe(&home, &args, side);
        let path = home.data.join("work/projects.yaml");
        let yaml = std::fs::read_to_string(path).unwrap();
        let id = yaml
            .lines()
            .find_map(|line| line.trim().strip_prefix("quiet_generation: "))
            .unwrap()
            .trim_matches('\'');
        assert_eq!(id.len(), 32);
        assert!(id.bytes().all(|byte| byte.is_ascii_hexdigit()));
        (
            seen.code,
            // Intentional difference (#125): the native answer names the date.
            seen.stdout.replace(", quiet until 2026-12-04", ""),
            seen.files
                .into_iter()
                .filter(|file| !file.starts_with("work/projects.yaml "))
                .collect::<Vec<_>>(),
            seen.events,
            mask_uuid(&yaml, id),
        )
    };
    let shown = |side: &Side| {
        let (code, stdout, files, events, yaml) = observe_quiet(side);
        json!([code, stdout, files, events, portable(yaml, &home.aliases)])
    };
    let expected = as_python(&home, &args, shown);
    assert_eq!(expected[0], 0);
}

#[test]
fn adding_a_source_also_normalizes_and_merges_saved_aliases() {
    strict(NOW);
    let home = shown_home(
        "source-repairs-aliases",
        "projects:\n  alpha:\n    tasks: []\n    sources:\n    - {kind: tracker, ref: 'https://example.com/browse/DEMO-1', checked_at: '2026-11-19T09:00:00+00:00'}\n    - {kind: tracker, ref: DEMO-1, reference: true}\n",
    );
    same(
        &home,
        &[
            "work",
            "project",
            "source",
            "alpha",
            "repo",
            "example/synthetic",
        ],
        "add a source with one existing tracker alias",
    );
    let saved = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
    let records = careerbrew_setup::value::yaml_read(&saved).unwrap();
    let sources = records["projects"]["alpha"]["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 2);
    assert_eq!(sources[0]["ref"], "DEMO-1");
    assert_eq!(sources[0]["reference"], true);
}

#[test]
fn project_since_compares_a_repository_read_in_a_terminal() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "terminal-since-repo",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("work/projects.yaml", "projects: {alpha: {sources: [{kind: repo, ref: demo/sample, checked_at: '2026-11-20T07:00:00+00:00'}]}}\n"),
            ("work/connectors.yaml", "connectors: [{kind: github, token: 'env:CB_SYNTHETIC_TOKEN'}]\n"),
        ],
    });
    let provider = home._dir.path().join("provider");
    let api = provider.join("api.github.com");
    std::fs::create_dir_all(&api).unwrap();
    std::fs::write(
        api.join("repos_demo_sample_pulls.json"),
        r#"[{"number":1,"updated_at":"2026-11-20T08:00:00Z"},{"number":2,"updated_at":"2026-11-19T09:00:00Z"}]"#,
    )
    .unwrap();
    oracle::sign_files(
        &mut home,
        &["provider/api.github.com/repos_demo_sample_pulls.json"],
    );
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        provider.to_str().unwrap(),
    );
    with_env(&mut home, "CB_SYNTHETIC_TOKEN", "synthetic");
    assert_same_tty(
        &home,
        &["work", "project", "check", "alpha", "--since"],
        "a stamped repository",
    );
}

#[test]
fn a_terminal_absorbs_a_note_by_the_project_named_in_its_content() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "absorb-by-document-name",
        cli: &[&["work", "project", "add", "alpha"]],
        files: &[
            ZONE,
            PLAIN,
            ("note.md", "Decision: alpha ships this week.\n"),
        ],
    });
    let note = home.data.join("note.md");
    let path = note.to_str().unwrap();
    assert_same_tty(
        &home,
        &["work", "project", "absorb", path],
        "match a project from the file text",
    );
}

/// A started replay task holds a git clone, whose index differs between two
/// runs. So compare everything but the clone's `.git` folder.
#[test]
fn learn_replay_start_matches_python() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "replay-start",
        cli: &[],
        files: &[PLAIN],
    });
    // The replay job has no `true` on its tool path.
    fake_tools(&mut home, &[("true", "exit 0")]);
    // Inside the home, so that the recorded paths are the same.
    let repo = home._dir.path().join("sample");
    std::fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        let mut cmd = std::process::Command::new("git");
        base(&mut cmd, &home);
        // Fixed commit times give fixed commit ids.
        cmd.env("GIT_AUTHOR_DATE", "2026-11-01T09:00:00+00:00")
            .env("GIT_COMMITTER_DATE", "2026-11-01T09:00:00+00:00");
        assert!(cmd
            .current_dir(&repo)
            .args(["-c", "user.name=Fixture"])
            .args(["-c", "user.email=fixture@example.invalid"])
            .args(args)
            .output()
            .unwrap()
            .status
            .success());
    };
    git(&["init", "--template=", "-q", "-b", "main"]);
    git(&["commit", "--allow-empty", "-qm", "chore: start"]);
    std::fs::create_dir(repo.join("tests")).unwrap();
    std::fs::write(repo.join("add.py"), "A = 1\n").unwrap();
    std::fs::write(repo.join("tests/test_add.py"), "B = 2\n").unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-qm", "feat: add numbers (#7)"]);
    let args = [
        "learn",
        "replay",
        "start",
        "alpha",
        "7",
        "--repo",
        repo.to_str().unwrap(),
        "--python",
        "true",
    ];
    let outcome = |side: &Side| {
        let mut seen = observe(&home, &args, side);
        seen.files.retain(|line| !line.contains("/.git/"));
        oracle::result(&seen)
    };
    // Intentional difference (#3349): the recorded runner always succeeds.
    let want = oracle::answer(&oracle::next_case(), oracle::start(&home, &args), || {
        outcome(&Side::Python)
    });
    assert_eq!(want["code"], 0);
    let got = outcome(&Side::Native);
    assert_eq!(got["code"], 2);
    assert!(got["stdout"]
        .as_str()
        .unwrap()
        .contains("The tests already pass before the PR."));
    assert!(!home.data.join("learn/alpha/replay/7.json").exists());
}

#[test]
fn learn_start_reads_the_repo_folder_as_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "start-repo-folder",
        cli: &[],
        files: &[PLAIN],
    });
    // A relative folder that is not there is named by its absolute path.
    same(
        &home,
        &["learn", "start", "alpha", "--repo", "./gone"],
        "learn.start missing relative folder",
    );
    // `[` in the folder's own path is not a pattern.
    let repo = home._dir.path().join("app [old]");
    std::fs::create_dir(&repo).unwrap();
    std::fs::write(repo.join("README.md"), "# Synthetic\n").unwrap();
    let args = ["learn", "start", "alpha", "--repo", repo.to_str().unwrap()];
    same(&home, &args, "learn.start bracket folder");
    let got = observe(&home, &args, &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
}

/// A damaged private file stops `cards publish` before it writes anything.
#[test]
fn a_damaged_private_file_stops_publish_before_the_first_write() {
    strict(NOW);
    let public = tempfile::tempdir().unwrap();
    let mut home = cards_home(
        "cards-private-damaged",
        &card(
            "How would you explain a synthetic retry loop?",
            "  private: true\n  source_id: synth02\n",
        ),
    );
    plant(
        &home,
        "tutor/private-explanations.yaml",
        "cards:\n- question: no id here\n",
    );
    plant(
        &home,
        "tutor/explanation-flags.json",
        r#"{"me-synth02": {"note": "unclear", "at": "2026-11-20T09:00:00+00:00"}}"#,
    );
    with_env(
        &mut home,
        "CAREERBREW_PUBLIC_CARDS",
        public.path().to_str().unwrap(),
    );
    let path = cards_path(&home);
    assert_refused_unwritten(&home, &["cards", "publish", &path], "damaged private file");
}

/// The longest one session may take from start to end.
const SESSION_DEADLINE: std::time::Duration = std::time::Duration::from_secs(60);

/// Runs one side up to its first prompt, presses Ctrl-C, and returns the
/// output and the exit code.
fn interrupted(home: &Home, args: &[&str], side: &Side, prompt: &str) -> (String, Option<i32>) {
    use std::process::Command;
    use std::time::Duration;
    restore(home);
    let command = if matches!(side, Side::Python) {
        let mut command = python(home, args);
        command.env("CAREERBREW_NATIVE", "off");
        command
    } else {
        let mut command = Command::new(BIN);
        command.args(args);
        base(&mut command, home);
        command
    };
    // CPython loses a signal that lands between its prompt and its read, and
    // then waits for input forever. So only Python gets a second Ctrl-C.
    let again = matches!(side, Side::Python).then(|| Duration::from_secs(10));
    let side = if again.is_some() { "Python" } else { "native" };
    let label = format!("{side} {args:?}");
    press_ctrl_c(command, &label, prompt, SESSION_DEADLINE, again)
}

/// Sends Ctrl-C once `prompt` shows, and once more after `again`. A session
/// still running at `deadline` is killed and fails the test by name.
fn press_ctrl_c(
    mut command: std::process::Command,
    label: &str,
    prompt: &str,
    deadline: std::time::Duration,
    mut again: Option<std::time::Duration>,
) -> (String, Option<i32>) {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::{Duration, Instant};
    // The input stays open: only the signal can end the wait.
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = child.stdout.take().unwrap();
    let (send, receive) = mpsc::channel();
    // Reads aside, so that no read can outlast the deadline.
    std::thread::spawn(move || {
        let mut chunk = [0; 1024];
        while let Ok(read @ 1..) = out.read(&mut chunk) {
            if send.send(chunk[..read].to_vec()).is_err() {
                break;
            }
        }
    });
    let ctrl_c = |id: u32| {
        let sent = Command::new("/bin/kill")
            .args(["-INT", &id.to_string()])
            .status()
            .unwrap();
        assert!(sent.success());
    };
    let started = Instant::now();
    let mut pressed = None;
    let mut seen = Vec::new();
    let status = loop {
        if pressed.is_none() && String::from_utf8_lossy(&seen).contains(prompt) {
            ctrl_c(child.id());
            pressed = Some(Instant::now());
        }
        match receive.recv_timeout(Duration::from_millis(100)) {
            Ok(chunk) => seen.extend(chunk),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => match child.try_wait().unwrap() {
                Some(status) => break status,
                None => std::thread::sleep(Duration::from_millis(10)),
            },
        }
        if pressed
            .zip(again)
            .is_some_and(|(at, after)| at.elapsed() >= after)
        {
            ctrl_c(child.id());
            again = None;
        }
        if started.elapsed() >= deadline {
            // Where the child waits, on Linux.
            let wait = std::fs::read_to_string(format!("/proc/{}/wchan", child.id()));
            let _ = child.kill();
            let _ = child.wait();
            panic!(
                "{label}: the session did not end in {deadline:?} (Ctrl-C sent: {}, waiting in: {}):\n{}",
                pressed.is_some(),
                wait.as_deref().unwrap_or("unknown"),
                String::from_utf8_lossy(&seen)
            );
        }
    };
    assert!(
        pressed.is_some(),
        "{label}: no prompt: {}",
        String::from_utf8_lossy(&seen)
    );
    (String::from_utf8(seen).unwrap(), status.code())
}

#[test]
fn a_session_that_ignores_ctrl_c_fails_in_bounded_time() {
    let mut deaf = std::process::Command::new("/bin/sh");
    deaf.args(["-c", "trap '' INT; echo ready; read line"]);
    let deadline = std::time::Duration::from_secs(2);
    let session = move || press_ctrl_c(deaf, "deaf", "ready", deadline, None);
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(session)).unwrap_err();
    let message = failed.downcast_ref::<String>().unwrap();
    assert!(
        message.contains("deaf: the session did not end"),
        "{message}"
    );
}

#[test]
fn ctrl_c_ends_a_session_as_python_does() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "ctrl-c",
        cli: &[],
        files: &[PLAIN],
    });
    for (args, prompt, code) in [
        (["drill", "session"], "press Enter to grade", 130),
        (["cards", "review"], "see the answer", 0),
    ] {
        let run = |side: &Side| {
            let (out, code) = interrupted(&home, &args, side, prompt);
            json!([portable(out, &home.aliases), code])
        };
        let want = as_python(&home, &args, run);
        assert_eq!(want[1], code, "{args:?}: {want}");
    }
}

/// #2268: Python reads an empty-like live state as empty, and prints `str()`
/// of the count only for a running feed. State and events are compared too.
#[test]
fn work_live_stop_reads_odd_states_as_python_does() {
    strict(NOW);
    for (id, state) in [
        ("rust24-live-stop-list", "[]"),
        ("rust24-live-stop-null", "null"),
        (
            "rust24-live-stop-text-count",
            "{\"cycles\": \"3\", \"running\": true}",
        ),
        ("rust24-live-stop-idle-word", "{\"cycles\": \"x\"}"),
        (
            "rust24-live-stop-running-word",
            "{\"cycles\": \"x\", \"running\": true}",
        ),
        (
            "rust24-live-stop-fraction",
            "{\"cycles\": 3.5, \"running\": true}",
        ),
        (
            "rust24-live-stop-none",
            "{\"cycles\": null, \"running\": 1}",
        ),
        (
            "rust24-live-stop-nested",
            "{\"cycles\": [1, \"a\", {\"b\": true}], \"running\": true}",
        ),
        (
            "rust24-live-stop-huge",
            "{\"cycles\": 100000000000000000000, \"running\": true}",
        ),
    ] {
        let h = prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[ZONE, PLAIN],
        });
        let snap = h.home.parent().unwrap().with_file_name("snap");
        for root in [h.data.clone(), snap.join("data")] {
            std::fs::create_dir_all(root.join("work/live")).unwrap();
            std::fs::write(root.join("work/live/state.json"), state).unwrap();
        }
        same(&h, &["work", "live", "stop"], id);
    }
}

/// A home whose saved settings are `settings`.
fn token_days_home(id: &'static str, settings: &str) -> Home {
    let h = prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[PLAIN],
    });
    let snap = h.home.parent().unwrap().with_file_name("snap");
    for root in [h.data.clone(), snap.join("data")] {
        std::fs::write(root.join("settings.yaml"), settings).unwrap();
    }
    h
}

/// The `created` value of the stored token.
fn created(home: &Home) -> String {
    let text = std::fs::read_to_string(home.data.join("day/web-token.json")).unwrap();
    let record: serde_json::Value = serde_json::from_str(&text).unwrap();
    record["created"].as_str().unwrap().to_owned()
}

/// #2268: the token age prints as Python's `max(1, int(value))`, or as the
/// default. The new token is random, so the printed answer and the stored
/// `created` value are compared.
#[test]
fn web_rotate_token_reads_the_token_age_as_python_does() {
    strict(NOW);
    let args = ["web", "rotate-token", "--yes"];
    for (id, value) in [
        ("rust24-token-days-text", "'45'"),
        ("rust24-token-days-word", "soon"),
        ("rust24-token-days-null", "null"),
        ("rust24-token-days-true", "true"),
        ("rust24-token-days-float", "3.0"),
        ("rust24-token-days-negative", "-5"),
        ("rust24-token-days-grouped", "' +1_000 '"),
        ("rust24-token-days-huge", "100000000000000000000"),
        ("rust24-token-days-huge-text", "'100000000000000000000'"),
        ("rust24-token-days-huge-float", "1.0e+30"),
    ] {
        let h = token_days_home(id, &format!("web_token_max_days: {value}\n"));
        let run = |side: &Side| {
            let got = observe(&h, &args, side);
            json!([got.code, got.stdout, created(&h)])
        };
        let want = as_python(&h, &args, run);
        assert_eq!(want[0], 0, "{id}");
    }
}

/// #2400: an age in other digits rotates the token; infinity is refused before
/// the first write.
#[test]
fn web_rotate_token_answers_a_token_age_in_other_digits_and_refuses_infinity() {
    strict(NOW);
    for (id, value, code) in [
        ("rust24-token-days-wide", "'４５'", 0),
        ("rust24-token-days-inf", ".inf", 2),
    ] {
        let h = token_days_home(id, &format!("web_token_max_days: {value}\n"));
        let native = observe(&h, &["web", "rotate-token", "--yes"], &Side::Native);
        assert_eq!(native.code, Some(code), "{id}");
        let wrote = native.files.iter().any(|file| file.starts_with("day/"));
        assert_eq!(wrote, code == 0, "{id}: {:?}", native.files);
    }
}

/// #2088: a connector the plugin policy's `allowed_connectors` leaves out
/// fails as one source; the other sources still run.
#[test]
fn work_collect_records_a_connector_the_policy_leaves_out() {
    strict(NOW);
    let cases: [(&str, &[(&str, &str)]); 2] = [
        (
            "rust24-collect-not-allowed-one",
            &[
                ZONE,
                PLAIN,
                ("work/sources.yaml", "sources:\n- kind: slack\n  token: env:SYNTH_SLACK_TOKEN\n- kind: gh\n"),
                (
                "plugins.lock.json",
                "{\"plugins\": {\"synth\": {\"name\": \"synth\", \"origin\": \"plugin:synth\", \"exec_allowed\": true, \"tree_sha256\": \"0\"}}}",
            ),
                (
                    "plugins/synth/careerbrew-plugin.yaml",
                    "name: synth\nversion: 0.1.0\ndescription: Synthetic.\npolicy:\n  allowed_connectors: [jira, github]\n",
                ),
            ][..],
        ),
        (
            "rust24-collect-not-allowed-none",
            &[
                ZONE,
                PLAIN,
                ("work/sources.yaml", "sources:\n- kind: slack\n  token: env:SYNTH_SLACK_TOKEN\n- kind: gh\n"),
                (
                "plugins.lock.json",
                "{\"plugins\": {\"synth\": {\"name\": \"synth\", \"origin\": \"plugin:synth\", \"exec_allowed\": true, \"tree_sha256\": \"0\"}}}",
            ),
                (
                    "plugins/synth/careerbrew-plugin.yaml",
                    "name: synth\nversion: 0.1.0\ndescription: Synthetic.\npolicy:\n  allowed_connectors: []\n",
                ),
            ][..],
        ),
    ];
    for (id, files) in cases {
        let mut h = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
        fake_tools(
            &mut h,
            &[("gh", "printf '%s\\n' 'synthetic gh failure' >&2; exit 1")],
        );
        assert_same(&h, &["work", "collect"], true, id);
    }
}

/// #2767: a title, a group, and an update outside ASCII stay native.
#[test]
fn project_text_outside_ascii_matches_python() {
    strict(NOW);
    let home = writers_home("accents");
    let added = added_as_python(
        &home,
        &[
            "work",
            "project",
            "add",
            "delta",
            "--title",
            "\u{a0}Étude — café 🚀 ",
            "--group",
            "équipe",
        ],
    );
    assert_eq!(added.0, Some(0), "{added:?}");
    // 200 characters pass and 201 fail, however many bytes they are.
    let (fits, long) = ("é".repeat(200), "é".repeat(201));
    for args in [
        &["work", "project", "set", "beta", "--title", "Über Beta"][..],
        &["work", "project", "set", "beta", "--group", "Équipe 東京"],
        &["work", "project", "set", "beta", "--title", &fits],
        &["work", "project", "set", "beta", "--title", &long],
        &["work", "project", "update", "beta", "team", "Prêt — relu"],
        &[
            "work",
            "project",
            "update",
            "beta",
            "team",
            "Première ligne\nDeuxième\u{a0}ligne 🚀\n",
        ],
    ] {
        same(&home, args, "project text outside ASCII");
    }
    // Each command restores the fixture: plant the accented records to show.
    plant(
        &home,
        "work/projects.yaml",
        "projects:\n  delta:\n    title: Étude — café 🚀\n    group: équipe 東京\n    sources: []\n    tasks: []\n",
    );
    same(
        &home,
        &["work", "project", "show", "delta"],
        "project text outside ASCII",
    );
    // `show` has no `--json`: `list` has, and it names the group.
    let list = ["work", "project", "list", "--json"];
    same(&home, &list, "project text outside ASCII");
    restore(&home);
    let seen = observe_current(&home, &list, &Side::Native);
    assert_eq!(seen.code, Some(0), "{seen:?}");
    let rows: serde_json::Value = serde_json::from_str(&seen.stdout).unwrap();
    assert_eq!(rows["projects"][0]["group"], "équipe 東京", "{seen:?}");
}

/// #2767: an update whose write receipt fails is saved once and never goes to
/// Python, which would save it again.
#[test]
fn an_update_with_a_failed_receipt_is_saved_once() {
    strict(NOW);
    let mut home = writers_home("update-receipt");
    with_env(&mut home, "CAREERBREW_RUST13_WRITE_TRACE", ".");
    restore(&home);
    let seen = observe_current(
        &home,
        &[
            "work",
            "project",
            "update",
            "beta",
            "team",
            "synthetic once",
        ],
        &Side::Native,
    );
    assert_eq!(seen.code, Some(0), "{seen:?}");
    let text = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
    assert_eq!(text.matches("synthetic once").count(), 1, "{text}");
}

/// #2767: the same for `time baseline`, which wrote the settings file.
#[test]
fn a_baseline_with_a_failed_receipt_is_saved_once() {
    strict(NOW);
    let mut home = writers_home("baseline-receipt");
    with_env(&mut home, "CAREERBREW_RUST13_WRITE_TRACE", ".");
    restore(&home);
    let seen = observe_current(
        &home,
        &["time", "baseline", "pm_update", "12"],
        &Side::Native,
    );
    assert_eq!(seen.code, Some(0), "{seen:?}");
    assert!(seen.stdout.contains("12 min (measured)"), "{seen:?}");
}

/// #2767: `--prd --check` reads any decimal digit, and names source rows in the
/// order of the table; the last row of a doubled id wins.
#[test]
fn prd_numbers_and_sources_are_checked_as_python_checks_them() {
    strict(NOW);
    let home = writers_home("prd-digits");
    let doc = "Plan slot: ٢ dev weeks\n\n## Problem\n\nUn café [S1].\n\n\
        ## Requirements\n\n| Id | Requirement | Estimate | Source |\n|---|---|---|---|\n\
        | R1 | Un | ５ dev weeks | [S1] |\n\n## Sources\n\n\
        | Id | Kind | Locator | Read |\n|---|---|---|---|\n\
        | S2 | rumor | b.md | 2026-10-27 |\n| S1 | rumor | a.md | 2026-10-27 |\n\
        | S3 | primary | c.md | 2026-10-27 |\n| S3 | rumor | c.md | 2026-10-27 |\n";
    plant(&home, "draft.md", doc);
    let path = home.data.join("draft.md");
    same(
        &home,
        &[
            "work",
            "project",
            "prd",
            "alpha",
            "--check",
            path.to_str().unwrap(),
        ],
        "work.project.prd digits and sources",
    );
}

/// #2767: a saved quiet date in any form `date.fromisoformat` reads.
#[test]
fn a_compact_or_week_quiet_date_is_read_as_python_reads_it() {
    strict(NOW);
    let home = writers_home("quiet-forms");
    // Each saved day is in the future: no new random generation is made.
    for saved in ["20991201", "2099-W10-2", "2099W10"] {
        plant(
            &home,
            "work/projects.yaml",
            &format!(
                "projects:\n  alpha:\n    quiet_until: '{saved}'\n    \
                 quiet_generation: ffffffffffffffffffffffffffffffff\n"
            ),
        );
        same_but_quiet_date(
            &home,
            &[
                "work",
                "project",
                "set",
                "alpha",
                "--quiet-until",
                "2099-12-31",
            ],
            saved,
        );
    }
}

/// #2767: `--check` reads a document with accents and emoji as Python does.
/// The selector U+FE0F is not a word character in Python, so the acronym after
/// it is checked, and a combining accent is not part of a path there.
#[test]
fn documents_outside_ascii_are_checked_as_python_checks_them() {
    strict(NOW);
    let home = writers_home("accented-documents");
    // The documents are written here: a shipped example could differ between
    // the recording tree and this one.
    for (command, heading) in [("explain", "One-minute version"), ("prd", "Problem")] {
        let doc = format!(
            "## {heading}\n\nRésumé ✔\u{fe0f}QZX — café 東京.\n- Un point — prêt [S1].\n\n\
             ## Sources\n\n| Id | Kind | Locator | Read |\n|---|---|---|---|\n\
             | S1 | primary | cafe\u{301}.md | 2026-10-27 |\n"
        );
        plant(&home, "draft.md", &doc);
        let path = home.data.join("draft.md");
        same(
            &home,
            &[
                "work",
                "project",
                command,
                "alpha",
                "--check",
                path.to_str().unwrap(),
            ],
            command,
        );
    }
}

// ---------- #2901: normal inputs that still started Python ----------

/// Row 12: a file path outside ASCII in `explain`, `prd`, `memory` and
/// `reference`.
#[test]
fn a_file_path_outside_ascii_matches_python() {
    strict(NOW);
    let home = writers_home("path-outside-ascii");
    let notes = home._dir.path().join("nötes");
    std::fs::create_dir(&notes).unwrap();
    let file = notes.join("idée.md");
    std::fs::write(&file, "# synthetic\n").unwrap();
    let file = file.to_str().unwrap().to_owned();
    for command in ["explain", "prd"] {
        same(
            &home,
            &["work", "project", command, "alpha", "--check", &file],
            command,
        );
    }
    plant(&home, "nötes/keep.md", "synthetic\n");
    let folder = home.data.join("nötes").display().to_string();
    for (path, label) in [
        ("/nonexistent-synthetic/gámma.md", "memory a file"),
        ("/nonexistent-synthetic/gámma/MEMORY.md", "memory an index"),
        (folder.as_str(), "memory a folder"),
    ] {
        same(&home, &["work", "project", "memory", "gamma", path], label);
    }
    let saved = "/nonexistent-synthetic/référence.md";
    let reference = ["work", "project", "reference", "alpha", saved];
    same(&home, &reference, "reference no source");
    // Saved by hand: `source` is not one of the commands of row 12.
    let records = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
    let with_source = records.replacen(
        "sources: []",
        &format!("sources:\n    - kind: doc\n      ref: {saved}"),
        1,
    );
    assert_ne!(with_source, records);
    plant(&home, "work/projects.yaml", &with_source);
    same(&home, &reference, "reference a saved source");
}

/// Row 13: the data folder spelled with `/` at the end or with `//`, or
/// outside ASCII.
#[test]
fn an_unusual_data_folder_path_matches_python() {
    strict(NOW);
    for (id, spelling) in [
        ("root-slash-end", "slash"),
        ("root-double-slash", "double"),
        ("root-outside-ascii", "outside-ascii"),
    ] {
        let mut home = writers_home(id);
        plant(&home, "logs/events.jsonl", TIMED_LOG);
        let base = home._dir.path().display().to_string();
        let name = home.data.file_name().unwrap().to_str().unwrap().to_owned();
        match spelling {
            "slash" => {
                let spelled = format!("{}/", home.data.display());
                with_env(
                    &mut home,
                    "CAREERBREW_HOME",
                    careerbrew_vault::test_home::marked(&spelled),
                );
            }
            "double" => with_env(
                &mut home,
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&format!("{base}//{name}")),
            ),
            _ => {
                let moved = home.data.with_file_name("dàta");
                std::fs::rename(&home.data, &moved).unwrap();
                home.data = moved;
            }
        }
        for args in [
            &["work", "project", "explain", "gamma"][..],
            &["work", "project", "prd", "alpha", "--slot", "2"],
            &["drill", "progress"],
            &["metrics", "time-saved"],
            &["metrics", "time-saved", "--json"],
        ] {
            same(&home, args, spelling);
        }
    }
}

/// Row 18: `work project source NAME` with no kind or no reference.
#[test]
fn a_source_without_kind_or_reference_matches_python() {
    strict(NOW);
    let home = writers_home("source-bare");
    for args in [
        &["work", "project", "source", "alpha"][..],
        &["work", "project", "source", "alpha", "doc"],
        &["work", "project", "source", "nope"],
    ] {
        same(&home, args, "source without kind or reference");
    }
}

/// Row 26: an invalid project name outside ASCII gets Python's name error.
#[test]
fn an_invalid_project_name_outside_ascii_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "name-outside-ascii",
        cli: &[
            &["work", "project", "add", "old-beta"],
            &[
                "work",
                "project",
                "deactivate",
                "old-beta",
                "--reason",
                "synthetic",
            ],
        ],
        files: &[PLAIN, ZONE],
    });
    for args in [
        &["work", "project", "add", "café"][..],
        // Its word `beta` overlaps the inactive project: a warning first.
        &["work", "project", "add", "café-beta"],
        // Invalid in ASCII too: the warning still comes first.
        &["work", "project", "add", "Old-beta"],
        &["work", "project", "show", "café"],
    ] {
        same(&home, args, "name outside ASCII");
    }
}

// Intentional difference from Python: privacy terms match JSON strings only.
#[test]
fn signals_redact_values_without_rewriting_booleans_or_keys() {
    strict(NOW);
    let home = signals_home("signals-empty", false, false);
    let item = signal_item(
        "q1",
        "impact",
        "dismissed",
        "2026-11-20T08:00:00Z",
        r#", "type":"question", "data":{"source":"github"}"#,
    );
    plant(&home, "day/inbox.json", &format!(r#"{{"items":[{item}]}}"#));
    plant(
        &home,
        "profile.yaml",
        "sensitive: ['false', muted, impact]\n",
    );
    let result = observe(&home, &["signals", "--json"], &Side::Native);
    assert_eq!(result.code, Some(0));
    let report: Value = serde_json::from_str(&result.stdout).unwrap();
    let row = &report["signals"][0];
    assert_eq!(row["muted"], false);
    assert_eq!(row["kind"], "[REDACTED]");
    assert_eq!(row["dismissed"], 1);
}

#[cfg(target_os = "linux")]
#[test]
fn status_skips_the_consumed_prefix() {
    activity_child(&["telemetry", "status"]);
    strict(NOW);
    let log = old_polls();
    let saved = state(&format!("{YES_TIME}, \"offset\": {}", log.len()));
    let h = telemetry_home("tel-cursor", YES, saved);
    let output = activity_reads(&h, &log, 0);
    assert!(output.contains("pending: 0"), "{output}");
}
