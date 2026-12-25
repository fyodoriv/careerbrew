//! rust-05 native handlers (`src/steps/rust05.rs`): parity with the Python
//! CLI in fresh synthetic homes for "config.show", "config.set",
//! "config.unset", "approvals.list",
//! "approvals.guidance", "approvals.show" and "approvals.decide", plus the
//! cases the native binary must refuse and a negative control.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::assert_same;
#[path = "common/seed.rs"]
pub mod seed;
use seed::prepare_setup;

use common::*;
use std::process::Command;

const NOW: &str = "2026-11-20T09:00:00";

/// Four synthetic receipts: pending, approved with a note, rejected with a
/// note, approved without one.
const RECORDS: &str = r#"[
  {"at": "2026-11-19T08:00:00+00:00", "by": "agent", "detail": "", "id": "aaaa0001", "note": "", "status": "pending", "title": "Synthetic pending"},
  {"at": "2026-11-19T08:01:00+00:00", "by": "agent", "decided_at": "2026-11-19T09:00:00+00:00", "detail": "", "id": "aaaa0002", "note": "only on weekdays", "status": "approved", "title": "Synthetic approved"},
  {"at": "2026-11-19T08:02:00+00:00", "by": "agent", "decided_at": "2026-11-19T09:00:00+00:00", "detail": "d", "id": "aaaa0003", "note": "ask first", "status": "rejected", "title": "Synthetic rejected"},
  {"at": "2026-11-19T08:03:00+00:00", "by": "agent", "decided_at": "2026-11-19T10:00:00+00:00", "detail": "", "id": "aaaa0004", "note": "", "status": "approved", "title": "Synthetic four"}
]"#;

/// Settings in the YAML subset the native writer covers.
const SETTINGS: &str = "ladder: generic-swe\nserve_port: 9000\nwork_days:\n- 0\n- 2\nbackup_targets: []\npm_slack: ''\nstart_web: false\ntimezone: null\nweb_server: native\n";

const PLAIN: (&str, &str) = (".plaintext", "");

/// 25 receipts, so `approvals list` shows only the last 20 and guidance
/// keeps 10 of its noted decisions.
fn many_records() -> &'static str {
    let mut rows = Vec::new();
    for i in 0..25 {
        let (status, extra) = match i % 3 {
            0 => ("pending", String::new()),
            1 => (
                "approved",
                format!(", \"decided_at\": \"2026-11-19T{:02}:00:00+00:00\"", i % 24),
            ),
            _ => (
                "rejected",
                // Ties on decided_at keep the file order (a stable sort).
                ", \"decided_at\": \"2026-11-19T07:00:00+00:00\"".to_owned(),
            ),
        };
        let note = if i % 3 == 0 { "" } else { "synthetic note" };
        rows.push(format!(
            "{{\"at\": \"2026-11-18T08:00:00+00:00\", \"id\": \"bbbb{i:04}\", \"note\": \"{note}\", \"status\": \"{status}\", \"title\": \"Synthetic {i}\"{extra}}}"
        ));
    }
    Box::leak(format!("[{}]", rows.join(", ")).into_boxed_str())
}

fn files(list: Vec<(&'static str, &'static str)>) -> &'static [(&'static str, &'static str)] {
    Box::leak(list.into_boxed_slice())
}

/// `observe` with extra environment variables on every side (the owner
/// switch `CAREERBREW_TEST_OWNER`, which the shared harness never sets).
fn observe_env(home: &Home, args: &[&str], side: &Side, extra: &[(&str, &str)]) -> Observed {
    restore(home);
    if extra == OWNER {
        common::mark_test_owner(&home.data);
    }
    let mut cmd = match side {
        Side::Python => {
            let mut cmd = python(home, args);
            cmd.env("CAREERBREW_NATIVE", "off");
            cmd
        }
        Side::Console => {
            let mut cmd = python(home, args);
            cmd.env("CAREERBREW_NATIVE_BIN", BIN);
            cmd
        }
        Side::Native => {
            let mut cmd = Command::new(BIN);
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
    walk(&home.data, &home.data, &mut files);
    files.sort();
    let events = std::fs::read_to_string(home.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(normalize)
        .collect();
    Observed {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        files,
        events,
    }
}

/// `assert_same` with extra environment variables.
fn assert_same_env(
    home: &Home,
    args: &[&str],
    extra: &[(&str, &str)],
    must_serve: bool,
    label: &str,
) -> bool {
    let direct = observe_env(home, args, &Side::Native, extra);
    let key = oracle::next_case();
    let inputs = serde_json::json!([args, extra, label]);
    let case = oracle::answer(
        &key,
        serde_json::json!([oracle::start(home, args), inputs]),
        || {
            let want = observe_env(home, args, &Side::Python, extra);
            let served = direct.code != Some(64);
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
            serde_json::json!({"inputs":inputs,"served":served,"python":oracle::result(&want)})
        },
    );
    assert_eq!(case["inputs"], inputs);
    oracle::compare(&case, &direct, must_serve, label)
}

fn control_env(home: &Home, args: &[&str], extra: &[(&str, &str)]) -> Observed {
    let inputs = serde_json::json!([args, extra]);
    let case = oracle::answer(
        &oracle::next_case(),
        serde_json::json!([oracle::start(home, args), inputs]),
        || {
            let want = observe_env(home, args, &Side::Python, extra);
            serde_json::json!({"inputs":inputs,"control":oracle::result(&want)})
        },
    );
    assert_eq!(case["inputs"], inputs);
    oracle::observed(case["control"].clone())
}

fn refused(home: &Home, args: &[&str], extra: &[(&str, &str)]) -> bool {
    observe_env(home, args, &Side::Native, extra).code == Some(64)
}

const OWNER: &[(&str, &str)] = &[("CAREERBREW_TEST_OWNER", "1")];

#[test]
fn approvals_readers_match_python() {
    strict(NOW);
    let homes = [
        prepare_setup(&Setup {
            id: "empty",
            cli: &[],
            files: &[],
        }),
        prepare_setup(&Setup {
            id: "plain-records",
            cli: &[],
            files: files(vec![PLAIN, ("approvals.json", RECORDS)]),
        }),
        prepare_setup(&Setup {
            id: "sealed-records",
            cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
            files: files(vec![("approvals.json", RECORDS)]),
        }),
        prepare_setup(&Setup {
            id: "many-records",
            cli: &[],
            files: files(vec![PLAIN, ("approvals.json", many_records())]),
        }),
        prepare_setup(&Setup {
            id: "requested",
            cli: &[&["approvals", "request", "Synthetic deploy step"]],
            files: &[],
        }),
    ];
    for home in &homes {
        assert_same(home, &["approvals", "list"], true, "approvals.list");
        assert_same(home, &["approvals", "guidance"], true, "approvals.guidance");
        for id in ["aaaa0001", "aaaa0002", "aaaa0003", "bbbb0004", "nosuch"] {
            assert_same(home, &["approvals", "show", id], true, "approvals.show");
        }
    }
}

#[test]
fn approvals_readers_refuse_what_they_cannot_match() {
    strict(NOW);
    let malformed = prepare_setup(&Setup {
        id: "malformed",
        cli: &[],
        files: files(vec![PLAIN, ("approvals.json", "[{\"id\": \"x\"}]")]),
    });
    // Python prints through `privacy.redact`, which reads the profile. A
    // profile that is not a map stops Python: native refuses.
    let odd = prepare_setup(&Setup {
        id: "odd-profile",
        cli: &[],
        files: files(vec![
            PLAIN,
            ("approvals.json", RECORDS),
            ("profile.yaml", "- one\n- two\n"),
        ]),
    });
    for (home, malformed_queue) in [(&malformed, true), (&odd, false)] {
        for args in [
            &["approvals", "list"][..],
            &["approvals", "guidance"],
            &["approvals", "show", "aaaa0002"],
        ] {
            // A validation error has a fixed message. A profile error
            // still requires the fallback before the first event.
            let served = malformed_queue;
            assert_eq!(
                assert_same(home, args, served, "approvals.show"),
                served,
                "{args:?}"
            );
        }
    }
    // A missing id preserves Python's choice of quotes.
    let plain = prepare_setup(&Setup {
        id: "plain-records",
        cli: &[],
        files: files(vec![PLAIN, ("approvals.json", RECORDS)]),
    });
    assert_same(
        &plain,
        &["approvals", "show", "no'such"],
        true,
        "approvals.show",
    );
}

#[test]
fn approvals_decide_matches_python() {
    strict(NOW);
    let plain = prepare_setup(&Setup {
        id: "plain-records",
        cli: &[],
        files: files(vec![PLAIN, ("approvals.json", RECORDS)]),
    });
    let zoned = prepare_setup(&Setup {
        id: "plain-zoned",
        cli: &[],
        files: files(vec![
            PLAIN,
            ("approvals.json", RECORDS),
            ("settings.yaml", "timezone: Asia/Tokyo\n"),
        ]),
    });
    let sealed = prepare_setup(&Setup {
        id: "sealed-records",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: files(vec![("approvals.json", RECORDS)]),
    });
    for home in [&plain, &zoned, &sealed] {
        let decide = ["approvals", "decide", "aaaa0001", "approved"];
        assert_same_env(home, &decide, OWNER, true, "approvals.decide");
        let noted = [
            "approvals",
            "decide",
            "aaaa0001",
            "rejected",
            "--note",
            "  synthetic note  ",
        ];
        assert_same_env(home, &noted, OWNER, true, "approvals.decide");
        // Without a terminal or the owner switch: `only you set goals`, exit 1.
        assert_same(home, &decide, true, "approvals.decide");
    }
}

#[test]
fn approvals_decide_refuses_before_any_write() {
    strict(NOW);
    let plain = prepare_setup(&Setup {
        id: "plain-records",
        cli: &[],
        files: files(vec![PLAIN, ("approvals.json", RECORDS)]),
    });
    let cases: [(&Home, &[&str]); 3] = [
        // Already decided, and an unknown id: Python's errors.
        (&plain, &["approvals", "decide", "aaaa0002", "approved"]),
        (&plain, &["approvals", "decide", "nosuch", "rejected"]),
        // Not a listed choice: argparse's usage error.
        (&plain, &["approvals", "decide", "aaaa0001", "maybe"]),
    ];
    for (home, args) in cases {
        let before = oracle::control(home, &["approvals", "list"]).files;
        let direct = observe_env(home, args, &Side::Native, OWNER);
        assert_eq!(direct.code, Some(2), "{args:?}");
        let mut records = direct.files.clone();
        records.retain(|file| !file.starts_with(".approvals.json.lock "));
        assert_eq!(records, before, "{args:?} changed the receipt store");
        assert_same_env(home, args, OWNER, true, "approvals.decide");
    }
}

#[test]
fn config_unset_matches_python() {
    strict(NOW);
    let homes = [
        prepare_setup(&Setup {
            id: "empty",
            cli: &[],
            files: &[],
        }),
        prepare_setup(&Setup {
            id: "plain-settings",
            cli: &[],
            files: files(vec![PLAIN, ("settings.yaml", SETTINGS)]),
        }),
        prepare_setup(&Setup {
            id: "set-by-cli",
            cli: &[
                &["config", "set", "serve_port", "9100"],
                &["config", "set", "work_days", "0,1,2"],
                &["config", "set", "ladder", "staff-x"],
            ],
            files: files(vec![PLAIN]),
        }),
    ];
    for home in &homes {
        for key in ["serve_port", "work_days", "ladder", "timezone", "nosuch"] {
            assert_same(home, &["config", "unset", key], true, "config.unset");
        }
    }
}

#[test]
fn config_unset_refuses_writes_it_cannot_match() {
    strict(NOW);
    let spaced = prepare_setup(&Setup {
        id: "spaced-value",
        cli: &[],
        files: files(vec![
            PLAIN,
            (
                "settings.yaml",
                "pm_report_title: Synthetic update\nserve_port: 9000\n",
            ),
        ]),
    });
    let sealed = prepare_setup(&Setup {
        id: "sealed-settings",
        cli: &[
            &["machine", "set", "personal"],
            &["config", "set", "serve_port", "9001"],
            &["data", "encrypt"],
        ],
        files: &[],
    });
    let listed = prepare_setup(&Setup {
        id: "not-a-map",
        cli: &[],
        files: files(vec![PLAIN, ("settings.yaml", "- a\n- b\n")]),
    });
    for home in [&spaced, &sealed] {
        assert_same(
            home,
            &["config", "unset", "serve_port"],
            true,
            "config.unset",
        );
    }
    let args = ["config", "unset", "ladder"];
    let before = oracle::control(&listed, &["approvals", "list"]).files;
    let direct = observe_env(&listed, &args, &Side::Native, &[]);
    assert_eq!(direct.code, Some(64));
    assert_eq!(direct.files, before);
    assert!(direct.stdout.is_empty() && direct.events.is_empty());
    assert_same(&listed, &args, false, "config.unset");
    // The same homes still serve an unset that writes nothing.
    assert_same(
        &spaced,
        &["config", "unset", "nosuch"],
        true,
        "config.unset",
    );
    assert_same(
        &sealed,
        &["config", "unset", "nosuch"],
        true,
        "config.unset",
    );
}

/// Settings with a list of strings, an unknown key and both time forms
/// PyYAML writes (`08:30` plain, `'19:15'` quoted).
const MIXED: &str = "backup_targets:\n- syn-a\n- syn-b\nsynthetic_extra: 5\nwork_start: 08:30\nwork_end: '19:15'\nbackup_icloud: true\n";

#[test]
fn config_show_matches_python() {
    strict(NOW);
    let homes = [
        prepare_setup(&Setup {
            id: "empty",
            cli: &[],
            files: &[],
        }),
        prepare_setup(&Setup {
            id: "plain-settings",
            cli: &[],
            files: files(vec![PLAIN, ("settings.yaml", SETTINGS)]),
        }),
        prepare_setup(&Setup {
            id: "mixed-settings",
            cli: &[],
            files: files(vec![PLAIN, ("settings.yaml", MIXED)]),
        }),
        prepare_setup(&Setup {
            id: "sealed-settings",
            cli: &[
                &["machine", "set", "personal"],
                &["config", "set", "serve_port", "9001"],
                &["data", "encrypt"],
            ],
            files: &[],
        }),
    ];
    for home in &homes {
        assert_same(home, &["config", "show"], true, "config.show");
    }
}

#[test]
fn config_show_refuses_what_it_cannot_match() {
    strict(NOW);
    let cases = [
        ("odd-profile", "serve_port: 9000\n", true),
        ("a-float", "synthetic_ratio: 1.5\n", false),
        ("a-map", "synthetic_extra:\n  a: 1\n", false),
        ("not-a-map", "- a\n- b\n", false),
        ("malformed", "serve_port: [\n", false),
        ("non-ascii", "pm_report_title: Synthetic caf\u{e9}\n", false),
    ];
    for (id, settings, profile) in cases {
        let mut list = vec![PLAIN, ("settings.yaml", settings)];
        if profile {
            list.push(("profile.yaml", "- one\n- two\n"));
        }
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: files(list),
        });
        let supported = matches!(id, "a-float" | "a-map" | "non-ascii");
        assert_eq!(
            assert_same(&home, &["config", "show"], supported, "config.show"),
            supported,
            "{id}"
        );
    }
    // `--help` is the compiled-in help page, served for a native command;
    // an extra word gets argparse's answer.
    let empty = prepare_setup(&Setup {
        id: "empty",
        cli: &[],
        files: &[],
    });
    assert_same(&empty, &["config", "show", "--help"], true, "config.show");
    let extra = &["config", "show", "extra"][..];
    assert_same(&empty, extra, true, "config.show");
}

const TEAM_LOCK: (&str, &str) = (
    "plugins.lock.json",
    r#"{"plugins":{"aa-squad":{"name":"aa-squad","version":"1","extends":"base-co"},"base-co":{"name":"base-co","version":"1"}}}"#,
);
const BASE_MANIFEST: (&str, &str) = (
    "plugins/base-co/careerbrew-plugin.yaml",
    "name: base-co\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults: {work_start: '08:00', work_end: '16:00', standup_days: [0, 2], work_wrap_minutes: 45, serve_port: 1}\n",
);
const BASE_TEAMS: (&str, &str) = (
    "plugins/base-co/teams.yaml",
    "team-a: {work_start: '07:30', target_level: staff}\nboth: {}\nbad: {work_start: wrong}\nzone: {standup_tz: Europe/Paris}\n",
);
const SQUAD_MANIFEST: (&str, &str) = (
    "plugins/aa-squad/careerbrew-plugin.yaml",
    "name: aa-squad\nversion: '1'\nextends: base-co\nteam_settings: teams.yaml\nsettings_defaults: {work_end: '18:00'}\n",
);
const SQUAD_TEAMS: (&str, &str) = ("plugins/aa-squad/teams.yaml", "both: {}\n");

fn team_home(id: &'static str, settings: &'static str) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: files(vec![
            PLAIN,
            TEAM_LOCK,
            BASE_MANIFEST,
            BASE_TEAMS,
            SQUAD_MANIFEST,
            SQUAD_TEAMS,
            ("settings.yaml", settings),
        ]),
    })
}

/// `team_settings.layers` under `config show`: base plugin first, then the
/// one that extends it, then the saved team; a saved key wins over all.
#[test]
fn config_show_layers_team_settings_as_python() {
    strict(NOW);
    let cases = [
        ("no-team", "serve_port: 9000\n"),
        ("team", "selected_team: team-a\n"),
        ("saved-wins", "selected_team: team-a\nwork_start: '10:00'\n"),
        ("unknown-team", "selected_team: nosuch\n"),
    ];
    for (id, settings) in cases {
        let home = team_home(id, settings);
        assert!(assert_same(&home, &["config", "show"], true, "config.show"));
        let native = observe(&home, &["config", "show"], &Side::Native);
        assert!(native.stdout.contains("plugin"), "{id}: {}", native.stdout);
        assert!(!native.stdout.contains("selected_team"), "{id}");
    }
    let lone = prepare_setup(&Setup {
        id: "saved-team-no-plugin",
        cli: &[],
        files: files(vec![PLAIN, ("settings.yaml", "selected_team: team-a\n")]),
    });
    assert!(assert_same(&lone, &["config", "show"], true, "config.show"));
}

/// Team time zones use the same setting validator as a direct write.
#[test]
fn config_show_refuses_team_settings_it_cannot_layer() {
    strict(NOW);
    let cases = [
        ("ambiguous-team", "selected_team: both\n"),
        ("invalid-default", "selected_team: bad\n"),
        ("zone-default", "selected_team: zone\n"),
        ("team-not-text", "selected_team: 7\n"),
    ];
    for (id, settings) in cases {
        let home = team_home(id, settings);
        let supported = id == "zone-default";
        assert_eq!(
            assert_same(&home, &["config", "show"], supported, "config.show"),
            supported,
            "{id}"
        );
    }
}

/// A base that is not installed, or a cycle, orders nothing; a plugin with
/// no `team_settings` gives no default; a sealed store reads the same.
#[test]
fn config_show_orders_and_skips_plugins_as_python() {
    strict(NOW);
    let unknown = prepare_setup(&Setup {
        id: "extends-unknown",
        cli: &[],
        files: files(vec![
            PLAIN,
            (
                "plugins.lock.json",
                r#"{"plugins":{"base-co":{"name":"base-co","version":"1","extends":"nosuch"}}}"#,
            ),
            BASE_MANIFEST,
            BASE_TEAMS,
        ]),
    });
    let cycle = prepare_setup(&Setup {
        id: "extends-cycle",
        cli: &[],
        files: files(vec![
            PLAIN,
            (
                "plugins.lock.json",
                r#"{"plugins":{"aa-squad":{"name":"aa-squad","version":"1","extends":"base-co"},"base-co":{"name":"base-co","version":"1","extends":"aa-squad"}}}"#,
            ),
            BASE_MANIFEST,
            BASE_TEAMS,
            SQUAD_MANIFEST,
            SQUAD_TEAMS,
        ]),
    });
    let no_teams = prepare_setup(&Setup {
        id: "defaults-without-teams",
        cli: &[],
        files: files(vec![
            PLAIN,
            (
                "plugins.lock.json",
                r#"{"plugins":{"base-co":{"name":"base-co","version":"1"}}}"#,
            ),
            (
                "plugins/base-co/careerbrew-plugin.yaml",
                "name: base-co\nversion: '1'\nsettings_defaults: {work_start: '08:00'}\n",
            ),
        ]),
    });
    let sealed = prepare_setup(&Setup {
        id: "sealed-team-settings",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: files(vec![
            TEAM_LOCK,
            BASE_MANIFEST,
            BASE_TEAMS,
            SQUAD_MANIFEST,
            SQUAD_TEAMS,
            ("settings.yaml", "selected_team: team-a\n"),
        ]),
    });
    for home in [&unknown, &cycle, &no_teams, &sealed] {
        assert!(assert_same(home, &["config", "show"], true, "config.show"));
    }
}

#[test]
fn config_show_refuses_a_missing_or_invalid_team_file() {
    strict(NOW);
    let cases: [(&str, &[(&str, &str)]); 2] = [
        ("team-file-missing", &[]),
        (
            "team-file-invalid",
            &[("plugins/base-co/teams.yaml", "- not\n- a map\n")],
        ),
    ];
    for (id, team_file) in cases {
        let mut list = vec![
            PLAIN,
            (
                "plugins.lock.json",
                r#"{"plugins":{"base-co":{"name":"base-co","version":"1"}}}"#,
            ),
            BASE_MANIFEST,
        ];
        list.extend_from_slice(team_file);
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: files(list),
        });
        assert!(refused(&home, &["config", "show"], &[]), "{id} must refuse");
        assert_same(&home, &["config", "show"], false, "config.show");
    }
}

#[test]
fn config_set_matches_python() {
    strict(NOW);
    let plain = prepare_setup(&Setup {
        id: "plain-settings",
        cli: &[],
        files: files(vec![PLAIN, ("settings.yaml", SETTINGS)]),
    });
    let mixed = prepare_setup(&Setup {
        id: "mixed-settings",
        cli: &[],
        files: files(vec![PLAIN, ("settings.yaml", MIXED)]),
    });
    let bare = prepare_setup(&Setup {
        id: "plain-no-file",
        cli: &[],
        files: files(vec![PLAIN]),
    });
    let sets: &[&[&str]] = &[
        &["work_start", "08:30"],
        &["work_end", "19:15"],
        &["work_end", "7:15"],
        &["serve_port", "8800"],
        &["serve_port", "70000"],
        &["serve_port", "abc"],
        &["serve_port", "88.5"],
        &["work_days", "4,0,2,2"],
        &["work_days", "9"],
        &["backup_icloud", "yes"],
        &["backup_icloud", "maybe"],
        &["ladder", "staff-x"],
        &["pm_slack", ""],
        &["timezone", "UTC"],
        &["web_server", "native"],
        &["web_server", "other"],
        &["time_baseline_standup", "12"],
        &["backup_targets", "syn-c, syn-d"],
        &["nosuch", "1"],
    ];
    for home in [&plain, &mixed, &bare] {
        for kv in sets {
            let args = ["config", "set", kv[0], kv[1]];
            assert_same(home, &args, true, "config.set");
        }
    }
    // Errors read nothing, so a sealed home serves them too.
    let sealed = prepare_setup(&Setup {
        id: "sealed-settings",
        cli: &[
            &["machine", "set", "personal"],
            &["config", "set", "serve_port", "9001"],
            &["data", "encrypt"],
        ],
        files: &[],
    });
    for kv in [["nosuch", "1"], ["serve_port", "70000"]] {
        let args = ["config", "set", kv[0], kv[1]];
        assert_same(&sealed, &args, true, "config.set");
    }
}

#[test]
fn config_set_refuses_before_any_write() {
    strict(NOW);
    let plain = prepare_setup(&Setup {
        id: "plain-settings",
        cli: &[],
        files: files(vec![PLAIN, ("settings.yaml", SETTINGS)]),
    });
    let spaced = prepare_setup(&Setup {
        id: "spaced-value",
        cli: &[],
        files: files(vec![
            PLAIN,
            ("settings.yaml", "pm_report_title: Synthetic update\n"),
        ]),
    });
    let sealed = prepare_setup(&Setup {
        id: "sealed-settings",
        cli: &[
            &["machine", "set", "personal"],
            &["config", "set", "serve_port", "9001"],
            &["data", "encrypt"],
        ],
        files: &[],
    });
    assert_same(
        &sealed,
        &["config", "set", "serve_port", "8800"],
        true,
        "sealed config",
    );
    for (home, key, value) in [
        (&plain, "pm_report_title", "Two words"),
        (&plain, "timezone", "Europe/Berlin"),
        (&spaced, "serve_port", "8800"),
    ] {
        assert_same(
            home,
            &["config", "set", key, value],
            true,
            "settings strings",
        );
    }
    let cases: [(&Home, &[&str]); 3] = [
        (&plain, &["config", "set", "work_steps", "synthetic"]),
        (&plain, &["config", "set", "standup_tz", "UTC"]),
        // A missing value: argparse's usage error.
        (&plain, &["config", "set", "work_start"]),
    ];
    for (home, args) in cases {
        let before = oracle::control(home, &["approvals", "list"]).files;
        let direct = observe_env(home, args, &Side::Native, &[]);
        let supported = args.len() == 4;
        assert_eq!(direct.code, Some(if supported { 0 } else { 2 }), "{args:?}");
        if !supported {
            assert_eq!(direct.files, before, "{args:?} wrote before refusing");
            assert!(direct.stdout.is_empty() && direct.events.is_empty());
        }
        assert_same(home, args, true, "config.set");
    }
}

#[test]
fn telemetry_off_matches_python() {
    strict(NOW);
    let plain = prepare_setup(&Setup {
        id: "plain-settings",
        cli: &[],
        files: files(vec![PLAIN, ("settings.yaml", SETTINGS)]),
    });
    let consented = prepare_setup(&Setup {
        id: "consent-yes",
        cli: &[],
        files: files(vec![PLAIN, ("settings.yaml", "telemetry_consent: 'yes'\n")]),
    });
    let bare = prepare_setup(&Setup {
        id: "plain-no-file",
        cli: &[],
        files: files(vec![PLAIN]),
    });
    for home in [&plain, &consented, &bare] {
        assert_same(home, &["telemetry", "off"], true, "telemetry.off");
    }
}

#[test]
fn telemetry_off_preserves_spaced_and_sealed_settings() {
    strict(NOW);
    let spaced = prepare_setup(&Setup {
        id: "spaced-value",
        cli: &[],
        files: files(vec![
            PLAIN,
            ("settings.yaml", "pm_report_title: Synthetic update\n"),
        ]),
    });
    let sealed = prepare_setup(&Setup {
        id: "sealed-settings",
        cli: &[
            &["machine", "set", "personal"],
            &["config", "set", "serve_port", "9001"],
            &["data", "encrypt"],
        ],
        files: &[],
    });
    assert_same(&sealed, &["telemetry", "off"], true, "sealed opt-out");
    assert_same(&spaced, &["telemetry", "off"], true, "telemetry.off");
}

/// A profile whose `sensitive` list names words these commands print.
const TERMS_PROFILE: (&str, &str) = (
    "profile.yaml",
    "name: Synthetic Person\nsensitive:\n  - synthetic\n  - settings\n  - nothing\n  - default\n  - terminal\n  - weekdays\n  - unknown approval\n",
);

/// Two receipts whose title and note hold a line break.
const BREAK_RECORDS: &str = r#"[
  {"at": "2026-11-19T08:00:00+00:00", "by": "agent", "detail": "", "id": "aaaa0001", "note": "", "status": "pending", "title": "Synthetic\npending"},
  {"at": "2026-11-19T08:01:00+00:00", "by": "agent", "decided_at": "2026-11-19T09:00:00+00:00", "detail": "", "id": "aaaa0002", "note": "only on week\ndays", "status": "approved", "title": "Syn\nthetic approved"}
]"#;

/// Every command prints through `say`: with terms to redact, the native
/// lines are Python's lines.
#[test]
fn lines_are_redacted_as_say_does() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "redacted",
        cli: &[],
        files: files(vec![
            PLAIN,
            ("approvals.json", RECORDS),
            ("settings.yaml", SETTINGS),
            TERMS_PROFILE,
        ]),
    });
    type Case<'a> = (&'a [&'a str], &'a [(&'a str, &'a str)], &'a str);
    let cases: [Case; 10] = [
        (
            &["config", "set", "serve_port", "8800"],
            &[],
            "serve_port = 8800 (saved to [REDACTED].yaml)\n",
        ),
        (
            &["config", "unset", "serve_port"],
            &[],
            "serve_port back to its [REDACTED]\n",
        ),
        (
            &["telemetry", "off"],
            &[],
            "telemetry off: [REDACTED] is sent\n",
        ),
        (
            &["approvals", "list"],
            &[],
            "aaaa0001  pending   [REDACTED] pending\naaaa0002  approved  [REDACTED] approved\naaaa0003  rejected  [REDACTED] rejected\naaaa0004  approved  [REDACTED] four\n",
        ),
        (
            &["approvals", "guidance"],
            &[],
            "2 note(s) from your decisions, newest first; agents see them when they ask:\n- approved: [REDACTED] approved \u{b7} only on [REDACTED]\n- rejected: [REDACTED] rejected \u{b7} ask first\n",
        ),
        (
            &["approvals", "show", "aaaa0001"],
            &[],
            "aaaa0001 pending: [REDACTED] pending\n",
        ),
        (
            &["approvals", "show", "aaaa0002"],
            &[],
            "aaaa0002 approved: [REDACTED] approved \u{b7} note: only on [REDACTED]\n",
        ),
        // The error line of `cli.main` is one `say` text too.
        (
            &["approvals", "show", "nosuch"],
            &[],
            "error: '[REDACTED] nosuch'\n",
        ),
        (
            &["approvals", "decide", "aaaa0001", "approved"],
            &[],
            "only you set goals: run this in your own [REDACTED], or use Goals in the web app\n",
        ),
        (
            &["approvals", "decide", "aaaa0001", "approved"],
            OWNER,
            "aaaa0001 approved\n",
        ),
    ];
    for (args, extra, line) in cases {
        assert_same_env(&home, args, extra, true, "redacted");
        let direct = observe_env(&home, args, &Side::Native, extra);
        assert_eq!(direct.stdout, line, "{args:?}");
    }
    assert_same(&home, &["config", "show"], true, "config.show redacted");
    let shown = observe_env(&home, &["config", "show"], &Side::Native, &[]);
    assert!(
        shown
            .stdout
            .lines()
            .any(|row| row
                .starts_with("ladder             generic-swe              [REDACTED].yaml ")),
        "{}",
        shown.stdout
    );

    // A profile with only a name gives no term these lines hold.
    let named = prepare_setup(&Setup {
        id: "named",
        cli: &[],
        files: files(vec![
            PLAIN,
            ("approvals.json", RECORDS),
            ("settings.yaml", SETTINGS),
            ("profile.yaml", "name: Synthetic Person\n"),
        ]),
    });
    for args in [&["config", "show"][..], &["approvals", "list"]] {
        assert_same(&named, args, true, "named");
        let direct = observe_env(&named, args, &Side::Native, &[]);
        assert!(!direct.stdout.contains("[REDACTED]"), "{args:?}");
    }

    // A record text with a line break is one `say` text over two lines. The
    // lists cannot tell where each text ends, so they go to Python; `show`
    // prints one text and is served.
    let broken = prepare_setup(&Setup {
        id: "redacted-break",
        cli: &[],
        files: files(vec![
            PLAIN,
            ("approvals.json", BREAK_RECORDS),
            TERMS_PROFILE,
        ]),
    });
    for args in [&["approvals", "list"][..], &["approvals", "guidance"]] {
        assert!(refused(&broken, args, &[]), "{args:?} must refuse");
        assert_same(&broken, args, false, "redacted-break");
    }
    assert_same(
        &broken,
        &["approvals", "show", "aaaa0002"],
        true,
        "redacted-break",
    );
}

/// Negative control for the config commands: two different values give a
/// different file and line, and an error writes no file.
#[test]
fn the_config_comparison_detects_a_planted_difference() {
    strict(NOW);
    let plain = prepare_setup(&Setup {
        id: "plain-settings",
        cli: &[],
        files: files(vec![PLAIN, ("settings.yaml", SETTINGS)]),
    });
    let a = observe(
        &plain,
        &["config", "set", "serve_port", "8800"],
        &Side::Native,
    );
    let b = oracle::control(&plain, &["config", "set", "serve_port", "8801"]);
    assert_ne!(a.files, b.files);
    assert_ne!(a.stdout, b.stdout);
    let error = observe(&plain, &["config", "set", "serve_port", "1"], &Side::Native);
    assert_eq!(error.code, Some(2));
    assert!(!error
        .files
        .iter()
        .any(|f| f.starts_with(".settings.yaml.lock")));
    let shown = observe(&plain, &["config", "show"], &Side::Native);
    let mixed = prepare_setup(&Setup {
        id: "mixed-settings",
        cli: &[],
        files: files(vec![PLAIN, ("settings.yaml", MIXED)]),
    });
    let other = oracle::control(&mixed, &["config", "show"]);
    assert_ne!(shown.stdout, other.stdout);
}

/// Negative control: the comparison sees a real difference. A decision
/// changes the saved receipts and the event rows; a different receipt
/// prints a different line and exit code.
#[test]
fn the_comparison_detects_a_planted_difference() {
    strict(NOW);
    let plain = prepare_setup(&Setup {
        id: "plain-records",
        cli: &[],
        files: files(vec![PLAIN, ("approvals.json", RECORDS)]),
    });
    let approved = observe_env(
        &plain,
        &["approvals", "decide", "aaaa0001", "approved"],
        &Side::Native,
        OWNER,
    );
    let rejected = control_env(
        &plain,
        &["approvals", "decide", "aaaa0001", "rejected"],
        OWNER,
    );
    assert_ne!(approved.files, rejected.files);
    assert_ne!(approved.events, rejected.events);
    let shown = observe(&plain, &["approvals", "show", "aaaa0002"], &Side::Native);
    let other = oracle::control(&plain, &["approvals", "show", "aaaa0003"]);
    assert_ne!(shown, other);
    assert_eq!((shown.code, other.code), (Some(0), Some(1)));
}

/// The job rankings are validated in Rust: every accepted and refused value,
/// over each settings file that Python reads (#1835).
#[test]
fn config_set_job_rankings_match_python() {
    strict(NOW);
    let home = |id: &'static str, settings: &'static str| {
        prepare_setup(&Setup {
            id,
            cli: &[],
            files: files(vec![PLAIN, ("settings.yaml", settings)]),
        })
    };
    let good = home("plain-settings", SETTINGS);
    let saved = home(
        "saved-rankings",
        "jobs_weakest_first: 7\njobs_last_funnel:\n- 9\n",
    );
    let bare = prepare_setup(&Setup {
        id: "plain-no-file",
        cli: &[],
        files: files(vec![PLAIN]),
    });
    for home in [&good, &saved, &bare] {
        for [key, value] in [
            ["jobs_weakest_first", "behavioral, coding"],
            ["jobs_weakest_first", "system-design"],
            ["jobs_weakest_first", ""],
            ["jobs_weakest_first", "cooking"],
            ["jobs_weakest_first", "coding,coding"],
            ["jobs_last_funnel", " 9, 4 ,2,1"],
            ["jobs_last_funnel", "0,0,0,0"],
            ["jobs_last_funnel", "1,2"],
            ["jobs_last_funnel", "1,2,3,4"],
            ["jobs_last_funnel", "9,4,2,x"],
            ["jobs_last_funnel", "1234567890,4,2,1"],
        ] {
            assert_same(home, &["config", "set", key, value], true, "config.set");
        }
    }
    // A settings file that the native editor cannot keep: exit 64, no write.
    let damaged = home("damaged-settings", "jobs_weakest_first: [coding\n");
    let listed = home("list-settings", "- coding\n");
    let locked = home("locked-settings", SETTINGS);
    let path = locked.data.join("settings.yaml");
    let mode = |bits| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(bits)).unwrap();
    };
    for home in [&damaged, &listed, &locked] {
        if std::ptr::eq(home, &locked) {
            mode(0o000);
        }
        let args = ["config", "set", "jobs_last_funnel", "4,3,2,1"];
        let direct = observe_env(home, &args, &Side::Native, &[]);
        assert_eq!(direct.code, Some(64), "{args:?}");
        assert!(direct.stdout.is_empty() && direct.events.is_empty());
    }
    mode(0o600);
}
