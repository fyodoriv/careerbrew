//! The repository's documented inputs must agree with the native readers.
use careerbrew_reports::{
    allowlists::{EVENT_NAMES, USER_COMMANDS, VIEW_ROUTES},
    telemetry,
};
use regex::Regex;
use std::collections::BTreeSet;

const DOC: &str = include_str!("../../../docs/telemetry-tiles.md");

fn section(title: &str) -> &'static str {
    let (_, body) = DOC
        .split_once(&format!("\n## {title}\n"))
        .unwrap_or_else(|| panic!("missing tile {title}"));
    body.split("\n## ").next().unwrap()
}

fn captures<'a>(text: &'a str, pattern: &str) -> BTreeSet<&'a str> {
    Regex::new(pattern)
        .unwrap()
        .captures_iter(text)
        .map(|m| m.get(1).unwrap().as_str())
        .collect()
}

#[test]
fn activity_commands_match_the_native_list() {
    let text = section("User activity: the fixed command list");
    let (_, list) = text.split_once("The list is").unwrap();
    let (list, _) = list.split_once("The queries below").unwrap();
    let mut commands = captures(list, r"`([a-z.]+)`");
    for label in ["cli.run", "command", "web.api", "telemetry.send"] {
        commands.remove(label);
    }
    assert_eq!(commands, USER_COMMANDS.iter().copied().collect());
}

#[test]
fn telemetry_keeps_the_route_of_every_web_view() {
    let served = careerbrew_web::server::VIEW_ROUTES;
    assert_eq!(
        served.iter().collect::<BTreeSet<_>>(),
        VIEW_ROUTES.iter().collect()
    );
}

fn known_events(query: &str) -> bool {
    let mut events = captures(query, r"\bevent\s*=\s*'([^']+)'");
    for group in captures(query, r"\bevent\s+IN\s*\(([^)]*)\)") {
        events.extend(captures(group, r"'([^']+)'"));
    }
    !events.is_empty() && events.iter().all(|event| EVENT_NAMES.contains(event))
}

#[test]
fn queries_use_known_events_and_exclude_missing_retention_matches() {
    let queries = DOC
        .split("```sql\n")
        .skip(1)
        .map(|rest| rest.split_once("```").unwrap().0)
        .collect::<Vec<_>>();
    assert_eq!(queries.len(), 18);
    for query in &queries {
        assert!(known_events(query), "{query}");
    }
    assert!(!known_events("event IN ('cli.run', 'synthetic.unknown')"));
    let retention = queries
        .iter()
        .find(|query| query.contains("LEFT JOIN"))
        .unwrap();
    assert!(!retention.contains("count(DISTINCT w2.distinct_id)"));
    assert!(retention.contains("nullIf(w2.distinct_id, '')"));
}

#[test]
fn work_tiles_use_emitted_fields_and_count_each_move_once() {
    let counts = careerbrew_workexec::end::step_outcomes(&[]);
    let keys = captures(
        section("Work days by version"),
        r"properties\.(steps_[a-z]+|needs_you)",
    );
    assert!(!keys.is_empty());
    for key in keys {
        assert!(counts.get(key).is_some(), "{key}");
    }
    for title in ["Work-day step durations", "Work-day step failures by class"] {
        assert!(
            section(title).contains("properties.changed = true"),
            "{title}"
        );
    }
    let fields = captures(
        section("Work-day funnel and asks"),
        r"properties\.([a-z_]+)",
    );
    assert!(fields.is_subset(&BTreeSet::from(["traps", "action", "ok", "signin"])));
}

#[test]
fn controls_include_zero_rows_and_proxy_fields_survive_filtering() {
    let controls = section("Web controls used");
    assert!(controls.contains("event = 'web.act'") && EVENT_NAMES.contains(&"web.act"));
    assert!(controls.contains("arrayJoin(WEB_ACTS)") && controls.contains("LEFT JOIN"));
    let proxy = section("LinkedIn proxy tool calls per week");
    assert!(proxy.contains("event = 'linkedin.tool'"));
    let keys = captures(proxy, r"properties\.([a-z_]+)");
    assert_eq!(keys, BTreeSet::from(["tool", "status"]));
    let row = serde_json::json!({"event":"linkedin.tool","ts":"2026-12-12T00:00:00Z","tool":"search_jobs","status":"allowed"});
    let event = telemetry::to_event(&row, "id", "");
    for key in keys {
        assert_eq!(event["properties"][key], row[key]);
    }
}

fn reserved(text: &str, model: &str) -> bool {
    text.lines()
        .map(|line| {
            line.split('#')
                .next()
                .unwrap()
                .split_whitespace()
                .collect::<String>()
        })
        .filter(|line| !line.is_empty())
        .eq([model])
}

#[test]
fn reservation_matches_the_single_local_route() {
    let root = tempfile::tempdir().unwrap();
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(root.path()),
    );
    std::env::remove_var("CAREERBREW_RUST23_REPO");
    let local = careerbrew_voice::models::routes()
        .unwrap()
        .into_iter()
        .filter(|route| route.name == "local")
        .collect::<Vec<_>>();
    assert_eq!(local.len(), 1);
    let route = &local[0];
    assert_eq!(route.provider, "ollama");
    assert!(!route.model.trim().is_empty());
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.agents/local-models");
    assert!(file.is_file());
    let text = std::fs::read_to_string(file).unwrap();
    assert!(reserved(&text, &route.model));
    assert!(!reserved(
        &format!("{text}\nsynthetic-extra\n"),
        &route.model
    ));
}

/// A script that reads cargo's JSON output must still print compile errors
/// (#1681): plain `json` sends them into the pipe, and the filter drops them.
#[test]
fn scripts_that_read_cargo_json_keep_compile_errors_visible() {
    cli_suites_have_explicit_targets();
    let scripts = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts");
    let plain = Regex::new(r"--message-format[= ]json([^-\w]|$)").expect("pattern");
    let hidden: Vec<String> = std::fs::read_dir(scripts)
        .expect("scripts folder")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "sh"))
        .filter(|path| {
            std::fs::read_to_string(path)
                .expect("script")
                .lines()
                .any(|line| plain.is_match(line))
        })
        .map(|path| path.display().to_string())
        .collect();
    assert_eq!(hidden, Vec::<String>::new());
}

/// One reader keeps the pinned clock the same in every crate (#1935).
#[test]
fn one_file_reads_the_pinned_clock() {
    fn walk(dir: &std::path::Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                if reads_the_clock(&text) {
                    found.push(path.display().to_string());
                }
            }
        }
    }
    fn reads_the_clock(text: &str) -> bool {
        // The name itself, or a `VAR` constant by any path (#2190).
        // Nor may a caller parse the text of the pin by its own forms (#3053).
        Regex::new(r#"\bvar(_os)?\(\s*&?\s*("CAREERBREW_NOW"|(\w+::)*VAR\b)"#)
            .unwrap()
            .is_match(text)
            || Regex::new(r"parse_from_str\(\s*&pinned\b")
                .unwrap()
                .is_match(text)
    }
    assert!(reads_the_clock(
        "NaiveDateTime::parse_from_str(\n    &pinned, form)"
    ));
    assert!(reads_the_clock("std::env::var(\n    \"CAREERBREW_NOW\")"));
    assert!(reads_the_clock(
        "std::env::var(careerbrew_vault::clock::VAR)"
    ));
    assert!(reads_the_clock("env::var_os(&clock::VAR)"));
    assert!(reads_the_clock("std::env::var(VAR)"));
    assert!(!reads_the_clock("std::env::var(VAR_OF_ANOTHER)"));
    assert!(!reads_the_clock("command.env(clock::VAR, now)"));
    assert!(!reads_the_clock(
        "std::env::set_var(\"CAREERBREW_NOW\", now)"
    ));
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let mut found = Vec::new();
    for entry in std::fs::read_dir(crates).unwrap() {
        let source = entry.unwrap().path().join("src");
        if source.is_dir() {
            walk(&source, &mut found);
        }
    }
    let reader = crates.join("vault/src/clock.rs").display().to_string();
    assert_eq!(
        found,
        [reader],
        "read the clock through careerbrew_vault::clock only"
    );
}

fn cli_suites_have_explicit_targets() {
    let manifest = include_str!("../Cargo.toml");
    assert!(manifest.contains("autotests = false"));
    assert!(manifest.contains("[[test]]"));

    // Exercise the same inventory the two hosted shares use. A new test
    // outside the manifest must fail even when all listed targets build.
    let dir = tempfile::tempdir().unwrap();
    let cli = dir.path().join("crates/cbcli");
    let tests = cli.join("tests");
    std::fs::create_dir_all(tests.join("groups")).unwrap();
    std::fs::write(
        cli.join("Cargo.toml"),
        "# native-cli-1\n[[test]]\nname = \"demo\"\npath = \"tests/groups/demo.rs\"\n",
    )
    .unwrap();
    std::fs::write(tests.join("listed.rs"), "").unwrap();
    std::fs::write(
        tests.join("groups/demo.rs"),
        "#![allow(clippy::duplicate_mod)]\n\n#[path = \"../listed.rs\"]\npub mod listed;\n",
    )
    .unwrap();
    let routes = || {
        std::process::Command::new("bash")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../scripts/native-suites.sh"
            ))
            .arg("routes")
            .current_dir(dir.path())
            .output()
            .unwrap()
    };
    let listed = routes();
    assert!(listed.status.success(), "{listed:?}");
    assert_eq!(listed.stdout, b"listed demo native-cli-1\n");
    std::fs::write(tests.join("forgotten.rs"), "").unwrap();
    let missing = routes();
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("forgotten"));
}
