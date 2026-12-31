//! Controls for the rust-03 pilot binary: byte parity with the frozen
//! actions reference, the argparse error text, the exit-64 refusals, the
//! event row, and the Python-compatible JSON writer.
use careerbrew_cli::registry::{parse, Json};
use careerbrew_cli::render::{py_dumps, py_string};
use std::path::Path;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
#[allow(dead_code)]
mod catalog {
    include!("../../../xtask/tests/fixtures/capture/catalog.rs");
}
const REFERENCE: &str = catalog::ACTIONS;
const ROOT_USAGE_HEAD: &str =
    "usage: careerbrew [-h] [--no-watch] [--no-web] [--no-refresh] [--version]\n";

/// Runs the binary in a fresh home with events off and `COLUMNS=80`.
fn native(home: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .env_clear()
        .env("CAREERBREW_HOME", home)
        .env("CAREERBREW_EVENTS", "off")
        .env("COLUMNS", "80")
        .output()
        .unwrap()
}

#[test]
fn project_set_rejects_ambiguous_group_and_goal_prefixes() {
    let home = tempfile::tempdir().unwrap();
    for args in ["--g team", "--g=team"] {
        let mut words = vec!["work", "project", "set", "billing"];
        words.extend(args.split_whitespace());
        let out = native(home.path(), &words);
        let error = text(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{error}");
        assert!(
            error.contains("ambiguous option: --g") && error.contains("--group, --goal"),
            "{error}"
        );
    }
    let registry = careerbrew_cli::registry::Registry::load().unwrap();
    let project = |options: &str| {
        let args = options
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        careerbrew_cli::args::parse(&registry, "work.project.set", &args).unwrap()
    };
    let both = project("billing --group team --goal delivery");
    assert_eq!(both.text("group"), Some("team"));
    assert_eq!(both.text("goal"), Some("delivery"));
    for short in ["--go", "--goa"] {
        assert_eq!(
            project(&format!("billing --group team {short} delivery")),
            both
        );
        assert_eq!(
            project(&format!("billing --group=team {short}=delivery")),
            both
        );
    }
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

fn files(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.push(path.strip_prefix(root).unwrap().display().to_string());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// Exercise each output flag. The required text option on work.feed.analyze
/// supplies input instead. A fresh home lacks some commands' prerequisites.
#[test]
fn registry_json_answers_are_objects() {
    let registry: serde_json::Value =
        serde_json::from_str(careerbrew_cli::registry::REGISTRY).unwrap();
    let repo = tempfile::tempdir().unwrap();
    for args in [
        vec!["init", "-q"],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.com",
            "commit",
            "-qm",
            "fixture",
            "--allow-empty",
        ],
    ] {
        assert!(Command::new("git")
            .current_dir(repo.path())
            .args(args)
            .env("HOME", repo.path())
            .status()
            .unwrap()
            .success());
    }
    let mut lists = 0;
    for row in registry["rows"].as_array().unwrap() {
        if !row["args"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["flag"] == "--json" && a["kind"] == "flag")
        {
            continue;
        }
        let name = row["name"].as_str().unwrap();
        let mut args: Vec<_> = name.split('.').collect();
        let extra: &[&str] = match name {
            "learn.replay.list" => &["fixture", "--repo", repo.path().to_str().unwrap()],
            "learn.replay.measure" => &["--repo", repo.path().to_str().unwrap(), "--limit", "1"],
            "telemetry.send" => &["--dry-run"],
            "jobs.metric" => &["funnel"],
            "day.loop" => &["status"],
            "day.handoff" => &["show"],
            "work.promise.stats" => &["--days", "7"],
            "work.proofs.view" => &["promo"],
            "work.proofs.save" => &["--file", "missing.json"],
            "teach.complete" => &["fixture", "--seconds", "1"],
            "work.proofs.import" | "work.session.open" | "work.project.rules" | "learn.status"
            | "learn.next" | "prep.check" | "indie.bet" | "indie.measure" => &["fixture"],
            "draft.fit" => &["--thread", "fixture"],
            "draft.replace" => &["fixture", "--file", "missing.txt"],
            "draft.route" => &["--ask", "fixture", "--directory", "{}"],
            "career.gain.add" => &[
                "--stage",
                "reply",
                "--tool",
                "careerbrew",
                "--how",
                "fixture",
                "--evidence",
                "fixture",
                "--spend-usd",
                "0",
            ],
            _ => &[],
        };
        args.extend_from_slice(extra);
        args.push("--json");
        let home = common::prepare_setup(&common::Setup {
            id: "registry-json",
            cli: &[],
            // Keep interactive sign-in and external pay lookups offline.
            files: if matches!(name, "jobs.levels-sign-in" | "jobs.levels") {
                &[(".plaintext", ""), ("machine.yaml", "role: corporate\n")]
            } else {
                &[(".plaintext", "")]
            },
        });
        let mut cmd = common::native_command(&home, &args);
        cmd.env("GIT_ALLOW_PROTOCOL", "file")
            .env("CAREERBREW_NOW", "2026-11-20T09:00:00");
        if name == "ops.install" {
            cmd.env("PATH", "");
        }
        let out = cmd.output().unwrap();
        let key = match name {
            "actions" => "actions",
            "cards.explain-queue" | "cards.next" => "cards",
            "learn.replay.list" => "replays",
            "report.list" => "reports",
            "signals" => "signals",
            "work.project.list" => "projects",
            "work.team.list" => "members",
            _ => "",
        };
        assert!(matches!(out.status.code(), Some(0..=64)), "{name}: {out:?}");
        let answer = serde_json::from_slice::<serde_json::Value>(&out.stdout);
        if !key.is_empty() {
            assert!(out.status.success(), "{name}: {out:?}");
            lists += 1;
        } else if !out.status.success() && answer.is_err() {
            continue;
        }
        let value = answer.unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(value.is_object(), "{name}");
        if !key.is_empty() {
            assert!(value[key].is_array(), "{name}: {key}");
        }
    }
    assert_eq!(lists, 8);
}

#[test]
fn actions_json_preserves_the_frozen_v5_rows() {
    let home = tempfile::tempdir().unwrap();
    let result = native(home.path(), &["actions", "--json"]);
    assert_eq!(result.status.code(), Some(0));
    assert!(result.stderr.is_empty());
    assert_eq!(
        text(&result.stdout),
        format!("{{\"actions\": {}}}\n", REFERENCE.trim_end())
    );
    let rows = parse(REFERENCE).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), catalog::COUNT);
    // Events off: nothing is written.
    assert!(files(home.path()).is_empty());
}

#[test]
fn a_name_selects_the_action_and_its_children() {
    let home = tempfile::tempdir().unwrap();
    let all = parse(REFERENCE).unwrap();
    for name in ["day", "config.set", "nosuch"] {
        let result = native(home.path(), &["actions", name, "--json"]);
        let rows = parse(text(&result.stdout)).unwrap();
        let expected: Vec<&Json> = all
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| {
                let own = row.get("name").unwrap().as_str().unwrap();
                own == name || own.starts_with(&format!("{name}."))
            })
            .collect();
        assert_eq!(
            rows.get("actions").unwrap().as_array().unwrap().len(),
            expected.len(),
            "{name}"
        );
    }
    let text_result = native(home.path(), &["actions", "nosuch"]);
    assert_eq!(
        text(&text_result.stdout),
        "0 action(s); the web app runs them in Actions; details: careerbrew actions --json\n"
    );
}

#[test]
fn the_text_listing_ends_with_the_count_line() {
    let home = tempfile::tempdir().unwrap();
    let result = native(home.path(), &["actions"]);
    assert_eq!(result.status.code(), Some(0));
    let out = text(&result.stdout);
    assert_eq!(out.lines().count(), catalog::COUNT + 1);
    assert!(out.ends_with(&format!(
        "\n{} action(s); the web app runs them in Actions; details: careerbrew actions --json\n",
        catalog::COUNT
    )));
}

#[test]
fn an_unknown_flag_prints_argparses_usage_error() {
    let home = tempfile::tempdir().unwrap();
    for (args, unknown) in [
        (&["actions", "--bogus"][..], "--bogus"),
        (&["actions", "a", "b"][..], "b"),
        (&["actions", "-x", "a", "b", "--json"][..], "-x b"),
    ] {
        let result = native(home.path(), args);
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        assert!(result.stdout.is_empty());
        let err = text(&result.stderr);
        assert!(err.starts_with(ROOT_USAGE_HEAD), "{err}");
        assert!(
            err.ends_with(&format!(
                "                  ...\ncareerbrew: error: unrecognized arguments: {unknown}\n"
            )),
            "{err}"
        );
    }
}

#[path = "common/cli_reference.rs"]
mod cli_reference;
mod common;
#[path = "common/oracle.rs"]
mod oracle;

/// Intentional difference (#223): `draft` has a scored judge and a `--yes` that
/// the recorded Python pages do not know.
/// #1205: nor do they know `day handoff --skill`.
fn before_223(page: &str) -> String {
    if page.starts_with("usage: careerbrew day handoff ") {
        return page
            .replace("\n                              [--skill SKILL]", "")
            .replace(
                "  --skill SKILL    add lessons: the skill the lesson is for, like work-day;\n                   the push address is checked, not your rights\n",
                "",
            );
    }
    if !page.starts_with("usage: careerbrew draft ") {
        return page.to_owned();
    }
    [
        (
            "judge a draft before it is saved: the channel, the\n                        mentions and seven scores; exit 1 on a failure\n",
            "check a draft's channel before it is saved: the owning\n                        channel, no duplicate thread, every mention a member;\n                        exit 1 on a failure\n",
        ),
        (" [--yes]\n                                [--json]\n", " [--json]\n"),
        (
            "  --yes              save without a PASS record; works for a person at a\n                     terminal only\n",
            "",
        ),
        ("--read-back READ_BACK [--yes]\n", "--read-back READ_BACK\n"),
        (
            "  --yes                 save without a PASS record; works for a person at a\n                        terminal only\n",
            "",
        ),
        (
            " [--scores SCORES]\n                              [--rewrite REWRITE]",
            "",
        ),
        (
            "  --scores SCORES       the judge's 1 to 5 for tag, ask, facts, voice, links,\n                        value and duplicate, as name=score,name=score\n  --rewrite REWRITE     the judge's new text; needed when a score is under 4\n",
            "",
        ),
    ]
    .iter()
    .fold(page.to_owned(), |page, (new, old)| page.replace(new, old))
}

/// Intentional difference (#1): `day update` has `--skip`, which the recorded
/// Python page does not know.
fn before_skip(page: &str) -> String {
    if !page.starts_with("usage: careerbrew day update ") {
        return page.to_owned();
    }
    page.replace("\n                             [--skip SKIP]", "")
        .replace(
            "  --skip SKIP           skip this step today and say why; pass no --status and\n                        no --summary\n",
            "",
        )
}

#[test]
fn native_help_matches_every_pinned_parser_page() {
    use careerbrew_cli::{events::Caps, registry::Registry, run, Env};
    let home = tempfile::tempdir().unwrap();
    let reg = Registry::load().unwrap();
    let env = Env {
        columns: Some("80".into()),
        stdout_is_terminal: false,
        caps: Caps {
            home: Some(home.path().into()),
            events_on: true,
            via: "cli",
        },
    };
    assert!(reg.help.len() >= 334);
    let newer = |path: &str| common::NEWER_PAGES.contains(&path);
    let pages = reg.help.iter().map(|(path, _)| path.as_str());
    let paths: Vec<_> = pages.filter(|path| !newer(path)).collect();
    let output = cli_reference::parser(
        home.path(),
        "native_help_matches_every_live_parser_page",
        &paths,
        None,
        "",
    );
    let mut expected = String::new();
    for (path, page) in &reg.help {
        // Intentional native help additions (#776, #1309). Check the exact suffix.
        if path == "cards next" {
            expected.push_str(
                page.strip_suffix(
                    "  --answer ID    show the answer and any explanation after recall\n",
                )
                .unwrap(),
            );
        } else if path == "exercises list" {
            expected.push_str(
                page.strip_suffix("  --number N    open one exercise without its solution\n")
                    .unwrap(),
            );
        } else if !newer(path) {
            if path == "day start" {
                // Intentional Python difference #27: disclose both repair cases.
                assert!(page
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .contains("empty or differs from the gh login"));
            }
            expected.push_str(&common::before_newer_options(
                &common::recorded_repair_help(&before_skip(&before_223(page))),
            ));
        }
        let mut argv: Vec<_> = path.split_whitespace().map(str::to_owned).collect();
        for flag in ["--he", "--hel", "--help", "-h"] {
            argv.push(flag.into());
            let result = run(&argv, &env);
            assert_eq!(result.code, 0, "{argv:?}");
            assert!(result.stderr.is_empty() && !result.emit_event, "{argv:?}");
            assert_eq!(&result.stdout, page, "{argv:?}");
            argv.pop();
        }
    }
    assert_eq!(output, expected);
    assert!(files(home.path()).is_empty());
}

#[test]
fn console_help_uses_the_catalog_for_root_and_groups_with_rollback() {
    use careerbrew_cli::registry::Registry;
    let reg = Registry::load().unwrap();
    let home = tempfile::tempdir().unwrap();
    let pages: Vec<_> = reg
        .help
        .iter()
        .filter(|(path, _)| {
            let key = path.replace(' ', ".");
            !reg.rows
                .iter()
                .any(|row| row.get("name").and_then(Json::as_str) == Some(&key))
        })
        .collect();
    assert!(pages.len() >= 53);
    let probe = "console_help_uses_the_catalog_for_root_and_groups_with_rollback";
    let paths: Vec<_> = pages.iter().map(|(path, _)| path.as_str()).collect();
    let out = cli_reference::parser(home.path(), probe, &paths, None, "False\n");
    for (path, page) in &pages {
        let mut args: Vec<_> = path.split_whitespace().collect();
        args.push("--help");
        let actual = native(home.path(), &args);
        assert_eq!(actual.status.code(), Some(0));
        assert!(actual.stderr.is_empty());
        assert_eq!(text(&actual.stdout), page);
    }
    let expected: String = pages
        .iter()
        // The native loop above checks board. The frozen Python answer predates it.
        .filter(|(path, _)| path.as_str() != "board")
        .map(|(_, page)| common::before_newer_options(&before_223(page)))
        .collect();
    assert_eq!(out, expected);
    for (key, value) in [
        ("COLUMNS", "120"),
        ("CAREERBREW_ROUTE_ACTIONS", "python"),
        ("CAREERBREW_NATIVE", "off"),
    ] {
        let out = cli_reference::parser(
            home.path(),
            probe,
            &["work priority"],
            Some((key, value)),
            "True\n",
        );
        assert!(out.starts_with("usage: careerbrew work priority"));
    }
    assert!(files(home.path()).is_empty());
}

#[test]
fn help_prints_the_stored_page_and_wins_over_unknown_arguments() {
    let home = tempfile::tempdir().unwrap();
    let root = native(home.path(), &["--help"]);
    assert_eq!(root.status.code(), Some(0));
    assert!(text(&root.stdout).starts_with(ROOT_USAGE_HEAD));
    assert_eq!(native(home.path(), &["-h"]).stdout, root.stdout);
    let page = native(home.path(), &["actions", "--help"]);
    assert!(text(&page.stdout).starts_with("usage: careerbrew actions [-h] [--json] [name]\n"));
    assert_eq!(
        native(home.path(), &["actions", "--bogus", "-h"]).stdout,
        page.stdout
    );
    let leaf = native(home.path(), &["config", "set", "--help"]);
    assert_eq!(leaf.status.code(), Some(0));
    assert!(text(&leaf.stdout).starts_with("usage: careerbrew config set"));
}

#[test]
fn argv_outside_the_pilot_exits_64() {
    let home = tempfile::tempdir().unwrap();
    assert_eq!(
        native(home.path(), &["nosuch", "--help"]).status.code(),
        Some(2)
    );
    let prefixed = native(home.path(), &["--no-watch", "actions"]);
    assert!(prefixed.status.success());
    assert_eq!(prefixed.stdout, native(home.path(), &["actions"]).stdout);
    for args in [
        &["config", "show"][..],
        &["actions", "--"][..],
        &["actions", "--json=1"][..],
        &["actions", "-hx"][..],
        &["where", "--json"][..],
        &["approvals decide", "--help"][..],
        &["config set", "-h"][..],
    ] {
        let result = native(home.path(), args);
        assert_eq!(result.status.code(), Some(64), "{args:?}");
        assert!(result.stdout.is_empty());
        assert!(text(&result.stderr).contains("native: unsupported "));
    }
    assert!(files(home.path()).is_empty());
}

#[test]
fn another_help_width_goes_to_python() {
    let home = tempfile::tempdir().unwrap();
    for args in [&["--help"][..], &["actions", "--bogus"][..]] {
        let result = Command::new(BIN)
            .args(args)
            .env_clear()
            .env("CAREERBREW_HOME", home.path())
            .env("CAREERBREW_EVENTS", "off")
            .env("COLUMNS", "120")
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(64), "{args:?}");
    }
}

/// Python prints the text listing through `say`, which redacts the owner's
/// terms in each line. The native listing does the same (issue #302).
#[test]
fn the_text_listing_is_redacted_as_say_does() {
    let home = tempfile::tempdir().unwrap();
    let plain = native(home.path(), &["actions"]);
    assert_eq!(plain.status.code(), Some(0));
    let plain = text(&plain.stdout).to_owned();
    // An input with no term changes nothing.
    std::fs::write(home.path().join("profile.yaml"), "").unwrap();
    let same = native(home.path(), &["actions"]);
    assert_eq!(same.status.code(), Some(0));
    assert_eq!(text(&same.stdout), plain);
    // A term is replaced in each line that has it; every other line stays.
    std::fs::write(home.path().join("sensitive-terms.txt"), "web app\n").unwrap();
    let redacted = native(home.path(), &["actions"]);
    assert_eq!(redacted.status.code(), Some(0));
    let redacted = text(&redacted.stdout);
    assert!(plain.contains("web app"));
    assert!(!redacted.contains("web app"));
    assert_eq!(redacted.lines().count(), plain.lines().count());
    let count = format!(
        "{} action(s); the [REDACTED] runs them in Actions; details: careerbrew actions --json",
        catalog::COUNT
    );
    assert_eq!(redacted.lines().last(), Some(count.as_str()));
    let mut changed = 0;
    for (after, before) in redacted.lines().zip(plain.lines()) {
        if after.contains("[REDACTED]") {
            changed += 1;
        } else {
            assert_eq!(after, before);
        }
    }
    assert!(changed >= 1);
    // --json is printed without redaction in Python too.
    let json = native(home.path(), &["actions", "--json"]);
    assert_eq!(json.status.code(), Some(0));
    assert_eq!(
        text(&json.stdout),
        format!("{{\"actions\": {}}}\n", REFERENCE.trim_end())
    );
}

/// Python stops with an error when the profile is not a map. The native
/// listing does not guess that text: it refuses, and Python runs.
#[test]
fn the_text_listing_goes_to_python_when_a_terms_source_is_odd() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("profile.yaml"), "- one\n- two\n").unwrap();
    assert_eq!(native(home.path(), &["actions"]).status.code(), Some(64));
    assert_eq!(
        native(home.path(), &["actions", "--json"]).status.code(),
        Some(0)
    );
}

#[test]
fn events_on_appends_one_content_free_row() {
    let home = tempfile::tempdir().unwrap();
    let result = Command::new(BIN)
        .args(["actions", "--json"])
        .env_clear()
        .env("CAREERBREW_HOME", home.path())
        .env("COLUMNS", "80")
        .env("CLAUDECODE", "1")
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(files(home.path()), ["logs/events.jsonl"]);
    let log = std::fs::read_to_string(home.path().join("logs/events.jsonl")).unwrap();
    assert_eq!(log.lines().count(), 1);
    let row = parse(log.trim_end()).unwrap();
    let Json::Object(pairs) = &row else {
        panic!("{log}")
    };
    let keys: Vec<&str> = pairs.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["command", "event", "ms", "status", "ts", "v", "via"]);
    assert_eq!(row.get("command").unwrap().as_str(), Some("actions"));
    assert_eq!(row.get("event").unwrap().as_str(), Some("cli.run"));
    assert_eq!(row.get("status").unwrap().as_str(), Some("ok"));
    assert_eq!(row.get("via").unwrap().as_str(), Some("agent"));
    // An argparse error or a help page writes nothing, as in Python.
    let quiet = tempfile::tempdir().unwrap();
    for args in [&["actions", "--bogus"][..], &["--help"][..]] {
        Command::new(BIN)
            .args(args)
            .env_clear()
            .env("CAREERBREW_HOME", quiet.path())
            .env("COLUMNS", "80")
            .output()
            .unwrap();
    }
    assert!(files(quiet.path()).is_empty());
}

#[test]
fn the_event_stamp_is_utc_seconds() {
    use careerbrew_cli::events::stamp;
    assert_eq!(stamp(0), "1970-01-01T00:00:00Z");
    assert_eq!(stamp(951_782_400), "2000-02-29T00:00:00Z");
    assert_eq!(stamp(1_763_506_799), "2025-11-18T22:59:59Z");
}

/// Known `json.dumps(s)` outputs from CPython 3.12 (`ensure_ascii=True`).
#[test]
fn the_string_writer_matches_python_samples() {
    for (value, python) in [
        ("plain", r#""plain""#),
        ("q\"b\\s/", r#""q\"b\\s/""#),
        ("\n\r\t\u{8}\u{c}", r#""\n\r\t\b\f""#),
        ("\u{0}\u{1f}\u{7f}", r#""\u0000\u001f\u007f""#),
        ("caf\u{e9} \u{2014}", r#""caf\u00e9 \u2014""#),
        ("\u{1f600}", r#""\ud83d\ude00""#),
        ("\u{ffff}\u{10000}", r#""\uffff\ud800\udc00""#),
    ] {
        let mut out = String::new();
        py_string(value, &mut out);
        assert_eq!(out, python, "{value:?}");
    }
}

/// A small deterministic generator (xorshift64*): no extra dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn char(&mut self) -> char {
        let pools: [(u32, u32); 5] = [
            (0, 0x80),
            (0x80, 0x800),
            (0x800, 0xd800),
            (0xe000, 0x10000),
            (0x10000, 0x110000),
        ];
        let (low, high) = pools[(self.next() % 5) as usize];
        char::from_u32(low + (self.next() % u64::from(high - low)) as u32).unwrap_or('x')
    }

    fn string(&mut self) -> String {
        (0..self.next() % 12).map(|_| self.char()).collect()
    }

    fn value(&mut self, depth: u32) -> Json {
        match (self.next() % if depth > 2 { 4 } else { 6 }, self.next() % 3) {
            (0, _) => Json::Null,
            (1, n) => Json::Bool(n == 0),
            (2, n) => Json::Number(["0", "-1.5", "1700000000.0001"][n as usize].to_owned()),
            (3, _) => Json::Str(self.string()),
            (4, _) => Json::Array(
                (0..self.next() % 4)
                    .map(|_| self.value(depth + 1))
                    .collect(),
            ),
            _ => Json::Object(
                (0..self.next() % 4)
                    .map(|_| (self.string(), self.value(depth + 1)))
                    .collect(),
            ),
        }
    }
}

/// Property: for any value, the writer's output is ASCII, parses back to
/// the same value (order and number text kept), and is stable.
#[test]
fn bare_commands_report_every_required_argument_like_argparse() {
    use careerbrew_cli::registry::Registry;
    let reg = Registry::load().unwrap();
    let names: Vec<_> = reg
        .rows
        .iter()
        .filter(|row| {
            row.get("route").is_none()
                && row
                    .get("args")
                    .unwrap()
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|arg| arg.get("required") == Some(&Json::Bool(true)))
        })
        .map(|row| row.get("name").unwrap().as_str().unwrap())
        // Intentional difference #3160: Python never parsed native-only commands.
        .filter(|name| !common::NEWER_PAGES.contains(&name.replace('.', " ").as_str()))
        .collect();
    assert!(names.len() >= 141);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let home = tempfile::tempdir().unwrap();
    let env = |cmd: &mut Command| {
        cmd.current_dir(&root)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home.path())
            .env("CAREERBREW_HOME", home.path())
            .env("CAREERBREW_EVENTS", "on")
            // The hand-over count would land under HOME (#1682).
            .env("XDG_STATE_HOME", "/dev/null")
            .env("DO_NOT_TRACK", "1")
            .env("COLUMNS", "80")
            .env("LINES", "24");
    };

    let out = cli_reference::parser(
        home.path(),
        "bare_commands_report_every_required_argument_like_argparse",
        &names,
        None,
        "",
    );
    let expected: Vec<(i32, String)> = out
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(expected.len(), names.len());
    for (name, (code, stderr)) in names.into_iter().zip(expected) {
        let mut cmd = Command::new(BIN);
        env(&mut cmd);
        let got = cmd.args(name.split('.')).output().unwrap();
        assert_eq!(code, 2, "{name}");
        assert_eq!(got.status.code(), Some(code), "{name}");
        assert_eq!(
            common::before_newer_options(&before_skip(&before_223(text(&got.stderr)))),
            stderr,
            "{name}"
        );
        assert!(got.stdout.is_empty(), "{name}");
    }
    for (args, columns) in [
        (&["config", "set"][..], "120"),
        (&["config", "set", "work_start"], "80"),
        (&["config set"], "80"),
    ] {
        let mut cmd = Command::new(BIN);
        env(&mut cmd);
        let got = cmd.env("COLUMNS", columns).args(args).output().unwrap();
        // A missing argument is named; a joined command path still refuses.
        let want = if args.len() > 1 { 2 } else { 64 };
        assert_eq!(got.status.code(), Some(want), "{args:?}");
        assert!(got.stdout.is_empty());
    }
    assert!(files(home.path()).is_empty());
}

#[test]
fn the_json_writer_round_trips_random_values() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for _ in 0..2000 {
        let value = rng.value(0);
        let dumped = py_dumps(&value);
        assert!(dumped.is_ascii(), "{dumped}");
        let back = parse(&dumped).unwrap();
        assert_eq!(back, value);
        assert_eq!(py_dumps(&back), dumped);
    }
}

/// Property on the real data: parsing and re-writing the committed registry
/// rows reproduces Python's own `json.dumps(rows, indent=1)` bytes.
#[test]
fn the_writer_reproduces_the_reference_bytes() {
    let rows = parse(REFERENCE).unwrap();
    assert_eq!(format!("{}\n", py_dumps(&rows)), REFERENCE);
}

#[test]
fn an_unset_home_with_events_on_goes_to_python_and_writes_nothing() {
    let cwd = tempfile::tempdir().unwrap();
    let result = Command::new(BIN)
        .args(["actions", "--json"])
        .env_clear()
        .env("COLUMNS", "80")
        .current_dir(cwd.path())
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(64));
    assert!(result.stdout.is_empty());
    assert!(files(cwd.path()).is_empty());
}

#[test]
fn an_unset_home_with_the_repo_writes_under_its_private_folder() {
    let repo = tempfile::tempdir().unwrap();
    let result = Command::new(BIN)
        .args(["actions", "--json"])
        .env_clear()
        .env("COLUMNS", "80")
        .env("CAREERBREW_NATIVE_REPO", repo.path())
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(files(repo.path()), ["private/logs/events.jsonl"]);
    let mode = std::fs::metadata(repo.path().join("private")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(mode.permissions().mode() & 0o777, 0o700);
}

#[test]
fn an_empty_home_exits_64_even_with_the_repo() {
    let repo = tempfile::tempdir().unwrap();
    let result = Command::new(BIN)
        .args(["actions", "--json"])
        .env_clear()
        .env("COLUMNS", "80")
        .env("CAREERBREW_HOME", " ")
        .env("CAREERBREW_NATIVE_REPO", repo.path())
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(64));
    assert!(files(repo.path()).is_empty());
}

#[test]
fn a_tilde_home_expands_as_python_does() {
    let user = tempfile::tempdir().unwrap();
    let result = Command::new(BIN)
        .args(["actions", "--json"])
        .env_clear()
        .env("COLUMNS", "80")
        .env("HOME", format!("{}/", user.path().display()))
        .env("CAREERBREW_HOME", "~/data")
        // The hand-over count would land under HOME (#1682).
        .env("XDG_STATE_HOME", "/dev/null")
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(files(user.path()), ["data/logs/events.jsonl"]);
}

#[test]
fn expand_user_matches_posixpath() {
    use careerbrew_cli::events::expand_user;
    let home = || Some("/h/".to_owned());
    assert_eq!(expand_user("/x", None).as_deref(), Some("/x"));
    assert_eq!(expand_user("~", home()).as_deref(), Some("/h"));
    assert_eq!(expand_user("~/a", home()).as_deref(), Some("/h/a"));
    assert_eq!(expand_user("~", Some("/".to_owned())).as_deref(), Some("/"));
    assert_eq!(expand_user("~other/a", home()), None);
    assert_eq!(expand_user("~/a", None), None);
}

#[test]
fn agent_discovery_keeps_operational_commands_and_skips_web_mirrors() {
    let home = tempfile::tempdir().unwrap();
    let result = native(home.path(), &["actions", "@agent", "--json"]);
    assert_eq!(result.status.code(), Some(0));
    let value = parse(text(&result.stdout)).unwrap();
    let rows = value.get("actions").unwrap().as_array().unwrap();
    let all = parse(REFERENCE).unwrap();
    assert_eq!(rows.len() + 20, all.as_array().unwrap().len());
    let names: Vec<_> = rows
        .iter()
        .filter_map(|row| row.get("name")?.as_str())
        .collect();
    assert!(names.contains(&"backup.restore"));
    assert!(!names.contains(&"config.show"));
}

fn query_home() -> common::Home {
    common::prepare_setup(&common::Setup {
        id: "console-queries",
        cli: &[],
        files: &[],
    })
}

#[test]
fn console_queries_match_without_loading_the_cli_or_writing_events() {
    let root = common::repo();
    let home = query_home();
    let version = format!("careerbrew {}\n", careerbrew_cli::events::version());
    let location = format!("{}\n", root.display());
    for (arg, want) in [("--version", &version), ("where", &location)] {
        let expected = cli_reference::console(&home, "module", &[arg], 0);
        assert_eq!(&expected, want);
        let mut cmd = Command::new(BIN);
        common::base(&mut cmd, &home);
        let actual = cmd
            .current_dir(&home.home)
            .env("CAREERBREW_NATIVE_REPO", &root)
            .arg(arg)
            .output()
            .unwrap();
        assert_eq!(actual.status.code(), Some(0));
        assert_eq!(text(&actual.stdout), expected);
        assert!(actual.stderr.is_empty());
        let probe = cli_reference::console(&home, "imports", &[arg], 0);
        assert_eq!(probe, format!("{want}False\n"));
    }
    assert_eq!(cli_reference::console(&home, "version", &[], 0), version);
    assert!(!home.data.exists(), "queries must not create a data root");
}

#[test]
fn where_uses_the_running_checkout_and_never_guesses_for_a_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let bin = root.join("target/release/careerbrew-native");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::create_dir_all(root.join("config")).unwrap();
    std::fs::write(root.join("config/native-routes.txt"), "").unwrap();
    std::fs::write(root.join("Cargo.toml"), "").unwrap();
    std::fs::copy(BIN, &bin).unwrap();
    // Another test can fork while the copy is open for writing, so Linux
    // may refuse the first start for a moment.
    let mut tries = 0;
    let direct = loop {
        match Command::new(&bin).env_clear().arg("where").output() {
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 50 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            result => break result.unwrap(),
        }
    };
    assert!(direct.status.success());
    assert_eq!(text(&direct.stdout), format!("{}\n", root.display()));
    let copy = root.join("standalone");
    std::fs::rename(bin, &copy).unwrap();
    for hint in [None, Some("."), Some(""), Some("/nonexistent-checkout")] {
        let mut cmd = Command::new(&copy);
        cmd.env_clear().current_dir(&root);
        if let Some(value) = hint {
            cmd.env("CAREERBREW_NATIVE_REPO", value);
        }
        let out = cmd.arg("where").output().unwrap();
        assert_eq!(out.status.code(), Some(64));
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn extra_arguments_and_python_rollback_reach_the_dispatcher() {
    let home = query_home();
    for args in [
        &["--version", "actions"][..],
        &["where", "--json"],
        &["actions"],
        &[],
    ] {
        let probe = cli_reference::console(&home, "dispatch", args, 7);
        assert_eq!(serde_json::from_str::<Vec<String>>(&probe).unwrap(), args);
        if !args.is_empty() && args != ["actions"] {
            common::assert_refused(&home, args, "no partial query");
        }
    }
}

#[test]
fn package_lock_telemetry_and_release_use_the_project_version() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
    let vault: toml::Table = toml::from_str(&read("crates/vault/Cargo.toml")).unwrap();
    assert_eq!(
        careerbrew_cli::events::version(),
        vault["package"]["version"].as_str().unwrap()
    );
    let version = vault["package"]["version"].as_str().unwrap();
    let lock: toml::Table = toml::from_str(&read("Cargo.lock")).unwrap();
    let versions: Vec<_> = lock["package"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["name"].as_str() == Some("careerbrew-vault"))
        .map(|p| p["version"].as_str().unwrap())
        .collect();
    assert_eq!(versions, [version]);
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("scripts")).unwrap();
    std::fs::create_dir_all(tmp.path().join("crates/vault")).unwrap();
    for path in [
        "scripts/release.sh",
        "crates/vault/Cargo.toml",
        "Cargo.lock",
    ] {
        std::fs::copy(root.join(path), tmp.path().join(path)).unwrap();
    }
    for value in ["1.2", "v1.2.3", "1.2.3-rc1", "", version] {
        let out = Command::new("/bin/bash")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .current_dir(tmp.path())
            .args(["scripts/release.sh", value])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{value}");
        let reason = if value == version {
            "must be higher than"
        } else {
            "usage: scripts/release.sh"
        };
        assert!(text(&out.stderr).contains(reason), "{value}");
    }
}

#[test]
fn option_groups_reject_every_ordered_conflict_before_dispatch() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let home = tempfile::tempdir().unwrap();
    let isolated = |cmd: &mut Command| {
        cmd.current_dir(&root)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home.path())
            .env("CAREERBREW_HOME", home.path())
            .env("CAREERBREW_EVENTS", "on")
            // The hand-over count would land under HOME (#1682).
            .env("XDG_STATE_HOME", "/dev/null")
            .env("DO_NOT_TRACK", "1")
            .env("COLUMNS", "80")
            .env("LINES", "24");
    };

    let out = cli_reference::parser(
        home.path(),
        "option_groups_reject_every_ordered_conflict_before_dispatch",
        &[],
        None,
        "",
    );
    let mut cases = 0;
    for line in out.lines() {
        let (argv, code, err): (Vec<String>, i32, String) = serde_json::from_str(line).unwrap();
        assert_eq!(code, 2);
        let mut native = Command::new(BIN);
        isolated(&mut native);
        let got = native.args(&argv).output().unwrap();
        assert_eq!(got.status.code(), Some(code), "{argv:?}");
        assert_eq!(
            common::before_newer_options(&before_223(text(&got.stderr))),
            err,
            "{argv:?}"
        );
        assert!(got.stdout.is_empty(), "{argv:?}");
        if cases == 0 {
            let piped = native.env_remove("COLUMNS").output().unwrap();
            assert_eq!(piped, got, "{argv:?}");
        }
        let other = native.env("COLUMNS", "120").output().unwrap();
        assert_eq!(other.status.code(), Some(2), "{argv:?}");
        assert_eq!(
            text(&other.stderr).lines().last(),
            err.lines().last(),
            "{argv:?}"
        );
        assert!(other.stdout.is_empty());
        cases += 1;
    }
    assert!(cases >= 21);
    assert!(files(home.path()).is_empty());
}

/// Review leftover (#3053): a person finds each native option in `--help`.
#[test]
fn help_names_the_native_only_options_below_the_recorded_text() {
    let home = tempfile::tempdir().unwrap();
    for (path, options) in [
        ("teach next", &["--daily"][..]),
        (
            "work proofs list",
            &["--check DRAFT", "--one-to-one", "--week-page"],
        ),
        ("work proofs view", &["--fill"]),
        ("day start", &["--gate"]),
        ("cards next", &["--answer ID"]),
        ("exercises list", &["--number N"]),
    ] {
        let mut args: Vec<_> = path.split_whitespace().collect();
        args.push("--help");
        let page = native(home.path(), &args);
        let page = text(&page.stdout);
        for option in options {
            assert!(page.contains(option), "{path}: {option}: {page}");
        }
    }
}

/// #3053: an import takes every pin that the shared clock reader takes.
#[test]
fn an_import_reads_the_pinned_clock_as_the_shared_reader_does() {
    for (pin, saved) in [
        ("2026-11-20 09:00:00+00:00", "2026-11-20T09:00:00+00:00"),
        ("2026-11-20", "2026-11-20T00:00:00+00:00"),
        ("2026-11-20T09:00:00.5+00:00", "2026-11-20T09:00:00+00:00"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        // The pinned clock works only in a marked test home (#1577).
        let home = careerbrew_vault::test_home::marked(temp.path().join("data"));
        std::fs::create_dir(&home).unwrap();
        std::fs::write(home.join(".plaintext"), "").unwrap();
        std::fs::write(home.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
        let sheet = temp.path().join("sheet.csv");
        std::fs::write(&sheet, "name\nalpha\n").unwrap();
        let done = Command::new(BIN)
            .args(["work", "project", "import", sheet.to_str().unwrap()])
            .env_clear()
            // The import refuses without a user home.
            .env("HOME", temp.path())
            .env("CAREERBREW_HOME", &home)
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NOW", pin)
            .output()
            .unwrap();
        assert!(done.status.success(), "{pin}: {}", text(&done.stderr));
        let projects = std::fs::read_to_string(home.join("work/projects.yaml")).unwrap();
        assert!(projects.contains(saved), "{pin}: {projects}");
    }
}
