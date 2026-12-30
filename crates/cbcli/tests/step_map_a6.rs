//! Recorded scenarios for project imports,
//! work-day timing (#263), sent promises (#268) and Notion imports.
//! Project records hold a random
//! `incarnation_id`, so a chain compares its output, events, file names and
//! the project records without that field.
mod common;
#[path = "common/day_home.rs"]
mod day_home;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use common::*;
use serde_json::{json, Value};
use std::fs;

const ZONE_ONLY: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PLAIN: (&str, &str) = (".plaintext", "");
const IMPORTED: &str = "2026-10-01T09:00:00+00:00";
const SHEET: &str = "tests/fixtures/projects/team-goals.csv";
const POLICY: &[&[&str]] = &[&["plugin", "add", "tests/fixtures/plugin-policy-1249"]];

/// A home whose `extra` files go beside the setup's. Their text is not static,
/// or not text.
fn home(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
    extra: &[(&str, &[u8])],
) -> Home {
    let h = oracle::prepare_setup(&Setup { id, cli, files });
    for (name, bytes) in extra {
        let path = h._dir.path().join("snap/data").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    h
}

fn data(h: &Home, name: &str) -> String {
    h.data.join(name).to_str().unwrap().to_owned()
}

fn argv(line: &str) -> Vec<String> {
    line.split(' ').map(str::to_owned).collect()
}

/// The saved projects without their random ids; null when sealed or absent.
fn records(h: &Home) -> Value {
    let Ok(text) = fs::read_to_string(h.data.join("work/projects.yaml")) else {
        return Value::Null;
    };
    let Some(canon) = careerbrew_vault::json_yaml::yaml_read(&text).ok() else {
        return Value::Null;
    };
    let mut every = careerbrew_setup::value::from_canon(&canon);
    if !every.is_object() {
        return Value::Null; // A sealed file reads as one long text.
    }
    if let Some(projects) = every["projects"].as_object_mut() {
        for record in projects.values_mut() {
            record.as_object_mut().unwrap().remove("incarnation_id");
        }
    }
    every
}

/// Runs the commands in one home, each at its own clock.
fn run(h: &Home, commands: &[(&str, Vec<String>)], side: &Side) -> Value {
    restore(h);
    let mut answers = Vec::new();
    let (mut files, mut events) = (Vec::new(), Vec::new());
    for (clock, args) in commands {
        strict(clock);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let seen = observe_current(h, &args, side);
        let stdout = common::before_session_contract(&seen.stdout);
        answers.push(json!([seen.code, stdout]));
        (files, events) = (seen.files, seen.events);
    }
    let mut names: Vec<&str> = files.iter().filter_map(|f| f.split(' ').next()).collect();
    // Intentional difference (#3142): `import notion` saves under the locks of
    // the other writers, so it leaves their lock files. The record lacks them.
    if commands
        .iter()
        .any(|(_, args)| args == &["import", "notion"])
    {
        let added = [
            ".profile-set.lock",
            "jobs/.applications.jsonl.lock",
            "work/.evidence.jsonl.lock",
        ];
        names.retain(|name| !added.contains(name));
    }
    json!([answers, names, events, records(h)])
}

fn chain(h: &Home, commands: &[(&str, Vec<String>)]) -> Value {
    let inputs: Vec<_> = commands
        .iter()
        .map(|(clock, args)| {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            json!([clock, oracle::portable_args(h, &args)])
        })
        .collect();
    strict(commands[0].0);
    let first: Vec<&str> = commands[0].1.iter().map(String::as_str).collect();
    let expected = oracle::answer(
        &format!("chain/{}", oracle::next_case()),
        json!([oracle::start(h, &first), inputs]),
        || run(h, commands, &Side::Python),
    );
    let native = run(h, commands, &Side::Native);
    assert_eq!(native, expected);
    native
}

fn at<'a>(clock: &'a str, lines: &[Vec<String>]) -> Vec<(&'a str, Vec<String>)> {
    lines.iter().map(|args| (clock, args.clone())).collect()
}

/// The native command refuses and leaves `file` as it was.
fn refused_unwritten(h: &Home, args: &[&str], file: &str) {
    let before = fs::read(h.data.join(file)).unwrap();
    let seen = observe_current(h, args, &Side::Native);
    assert_eq!(seen.code, Some(64), "{args:?}: {}", seen.stdout);
    assert_eq!(fs::read(h.data.join(file)).unwrap(), before, "{args:?}");
}

fn import(source: &str) -> Vec<String> {
    vec![
        "work".into(),
        "project".into(),
        "import".into(),
        source.into(),
    ]
}

#[test]
fn a_sheet_is_imported_again_and_extended_by_json_rows() {
    strict(IMPORTED);
    let again = "name,title,group,parent,links,trackers\n\
        billing,Billing revamp phase 2,,,,BILL-1 BILL-9\n\
        payments,Payments platform,q4-cutline,,,PAY-1\n";
    let bad = "name,title,parent,links\nalpha,Alpha,beta,\nbeta,Beta,alpha,\n\
        gamma,Gamma,nowhere,gamma\n,No name,,\nalpha,Again,,\ndelta,Delta,,ghost\n";
    let h = home(
        "a6-import",
        &[],
        &[PLAIN, ZONE_ONLY],
        &[
            ("imports/again.csv", again.as_bytes()),
            ("imports/bad.csv", bad.as_bytes()),
        ],
    );
    let dry: Vec<String> = [import(SHEET), vec!["--dry-run".into()]].concat();
    let mut check = argv("work project check billing BILL-1 --status");
    check.push("epic 3 of 5".into());
    chain(
        &h,
        &at(
            IMPORTED,
            &[
                import(&data(&h, "imports/bad.csv")),
                dry,
                argv("work project list"),
                import(SHEET),
                argv("work project show billing"),
                argv("work project show payments"),
                argv("work project show checkout-analytics"),
                check,
                import(&data(&h, "imports/again.csv")),
                argv("work project show billing"),
                import("tests/fixtures/projects/cutline.json"),
                argv("work project show search-ranking"),
                argv("work project show checkout"),
            ],
        ),
    );
}

#[test]
fn a_sheet_link_reads_the_export_and_a_bad_source_names_the_fix() {
    strict(IMPORTED);
    let mut h = home(
        "a6-sheet",
        &[],
        &[PLAIN, ZONE_ONLY],
        &[("imports/goals.xlsx", b"PK\x03\x04\xff\xfe\x00binary")],
    );
    let fixtures = repo().join("tests/fixtures/http");
    with_env(
        &mut h,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    let link = "https://docs.google.com/spreadsheets/d/sheet-cutline-q4/edit#gid=0";
    let private = "https://docs.google.com/spreadsheets/d/sheet-private/edit";
    let no_name = "tests/fixtures/http/docs.google.com/spreadsheets_d_sheet-private_export.html";
    chain(
        &h,
        &at(
            IMPORTED,
            &[
                import(SHEET),
                import(link),
                argv("work project show reports"),
                import(&data(&h, "imports/goals.xlsx")),
                import(private),
                import("https://sheets.example.com/goals.csv"),
                import(no_name),
            ],
        ),
    );
}

#[test]
fn a_sheet_link_keeps_its_tab_and_a_published_sheet_its_csv() {
    let url = |link| careerbrew_memory::project_import::sheet_csv_url(link).unwrap();
    assert_eq!(
        url("https://docs.google.com/spreadsheets/d/abc_1-x/edit?usp=sharing#gid=42"),
        "https://docs.google.com/spreadsheets/d/abc_1-x/export?format=csv&gid=42"
    );
    assert_eq!(
        url("https://docs.google.com/spreadsheets/d/e/2PACX-pub/pubhtml"),
        "https://docs.google.com/spreadsheets/d/e/2PACX-pub/pub?output=csv"
    );
}

#[test]
fn the_sheet_link_obeys_the_plugin_host_policy() {
    strict(IMPORTED);
    let mut h = home("a6-policy", POLICY, &[PLAIN, ZONE_ONLY], &[]);
    let fixtures = repo().join("tests/fixtures/http");
    with_env(
        &mut h,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    let seen = chain(
        &h,
        &at(
            IMPORTED,
            &[
                import("https://docs.google.com/spreadsheets/d/sheet-cutline-q4/edit"),
                argv("work project list"),
            ],
        ),
    );
    let said = seen[0][0][1].as_str().unwrap();
    assert!(
        said.contains("not in the plugin policy allowed_hosts"),
        "{said}"
    );
}

#[test]
fn added_and_edited_projects_refuse_unknown_names_and_loops() {
    strict(IMPORTED);
    let h = home("a6-graph", &[], &[PLAIN, ZONE_ONLY], &[]);
    let mut add = argv("work project add billing --parent payments --link payments --group q4");
    add.extend(["--title".to_owned(), "Billing revamp".to_owned()]);
    chain(
        &h,
        &at(
            IMPORTED,
            &[
                argv("work project add payments"),
                add,
                argv("work project add ledger --parent nowhere"),
                argv("work project set billing --link ghost"),
                argv("work project set billing --unlink ledger"),
                argv("work project add ledger"),
                argv("work project set billing --parent none --group none --link ledger --unlink payments"),
                argv("work project show billing"),
                argv("work project set billing --parent payments"),
                argv("work project list"),
                argv("work project set payments --parent billing"),
                argv("work project set payments --parent payments"),
                argv("work project list"),
            ],
        ),
    );
}

#[test]
fn imported_titles_are_sealed_and_kept_from_a_pipe() {
    strict(IMPORTED);
    let canary = "name,title,parent\nzebra,PROJECTZEBRA rollout,payments\n";
    let h = home(
        "a6-sealed",
        &[],
        &[ZONE_ONLY],
        &[("imports/canary.csv", canary.as_bytes())],
    );
    let seen = chain(
        &h,
        &at(
            IMPORTED,
            &[
                import(SHEET),
                import(&data(&h, "imports/canary.csv")),
                argv("work project show zebra"),
                argv("work project show billing"),
                argv("work project list"),
            ],
        ),
    );
    let said = seen[0].to_string();
    assert!(
        !said.contains("PROJECTZEBRA") && !said.contains("Billing revamp"),
        "{said}"
    );
    let raw = fs::read(h.data.join("work/projects.yaml")).unwrap();
    assert!(raw.starts_with(careerbrew_vault::MAGIC));
    assert!(!raw.windows(12).any(|part| part == b"PROJECTZEBRA"));
    let title = b"Billing revamp";
    assert!(!raw.windows(title.len()).any(|part| part == title));
}

const PORT: u16 = 8765;
const TOKEN: &str = "synthetic-token-synthetic-token";

fn get(h: &Home, path: &str) -> Value {
    let ctx = careerbrew_vault::transfer::Context::from_env().unwrap();
    let state = State::new(ctx, PORT, Some(TOKEN.to_owned()), h.home.join("dist"));
    let request = Request {
        method: "GET".to_owned(),
        target: path.to_owned(),
        headers: vec![
            ("Host".to_owned(), format!("127.0.0.1:{PORT}")),
            ("X-Careerbrew-Token".to_owned(), TOKEN.to_owned()),
        ],
        http09: false,
    };
    match state.handle(&request, b"") {
        Outcome::Forward(_) => panic!("{path} was forwarded"),
        Outcome::Answer(response) => {
            assert_eq!(response.status, 200, "{path}");
            serde_json::from_slice(&response.body).unwrap()
        }
    }
}

/// Python's view of the same home, recorded.
fn view(h: &Home, function: &str) -> Value {
    let start = oracle::start(h, &["GET", function]);
    oracle::answer(&format!("view/{}", oracle::next_case()), start, || {
        let code = format!(
            "from careerbrew import server; print(server._encode(server.{function}()).decode())"
        );
        let mut cmd = std::process::Command::new(repo().join(".venv/bin/python"));
        base(&mut cmd, h);
        let out = cmd.args(["-c", &code]).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    })
}

const BUNDLE: &str = "tests/fixtures/notion-bundle";

/// The bundle in `imports/notion`, with one card in Notion's markdown.
fn notion(id: &'static str) -> Home {
    let mut files: Vec<(String, Vec<u8>)> = fs::read_dir(repo().join(BUNDLE))
        .unwrap()
        .map(Result::unwrap)
        .map(|entry| {
            let name = entry.file_name().into_string().unwrap();
            (
                format!("imports/notion/{name}"),
                fs::read(entry.path()).unwrap(),
            )
        })
        .collect();
    files.sort();
    for (name, bytes) in &mut files {
        if name.ends_with("flashcards.json") {
            let mut cards: Value = serde_json::from_slice(bytes).unwrap();
            cards[0]["question"] = json!("**What is a \\^heap?** __Why__ `useMemo`?");
            *bytes = cards.to_string().into_bytes();
        }
    }
    files.push((
        "profile.yaml".into(),
        b"name: Test\nskills:\n  python: 4\n".to_vec(),
    ));
    let report = "# Evaluation: Zzalpha \u{2014} Staff Engineer\n\n\
        **URL:** https://jobs.example.com/1\n**Score:** 4.6/5\n";
    files.push(("career-ops/reports/001-s.md".into(), report.into()));
    let extra: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), &b[..])).collect();
    home(id, &[], &[PLAIN, ZONE_ONLY], &extra)
}

#[test]
fn a_notion_bundle_lands_in_each_feature() {
    const SOON: &str = "2025-01-01T09:00:00+00:00";
    const LATER: &str = "2026-01-01T09:00:00+00:00";
    strict(SOON);
    let h = notion("a6-notion");
    let mut commands = at(
        SOON,
        &[
            argv("import notion"),
            argv("import notion --check"),
            argv("library list"),
            argv("library show st1"),
            argv("work promo --ladder generic-swe --level senior"),
            argv("review"),
            argv("jobs strategy"),
        ],
    );
    commands.push((LATER, argv("jobs strategy")));
    let seen = chain(&h, &commands);
    // A real loop keeps the company out for one season only.
    let strategy = |n: usize| seen[0][n][1].as_str().unwrap().to_owned();
    assert!(
        strategy(6).contains("dream=0") && !strategy(6).contains("dream: 1"),
        "{}",
        strategy(6)
    );
    assert!(strategy(7).contains("dream: 1"), "{}", strategy(7));

    let read = |name: &str| fs::read_to_string(h.data.join(name)).unwrap();
    let rows = |name: &str| -> Vec<Value> {
        read(name)
            .lines()
            .map(|row| serde_json::from_str(row).unwrap())
            .collect()
    };
    let stages: Vec<String> = rows("jobs/applications.jsonl")
        .iter()
        .map(|a| {
            format!(
                "{} {}",
                a["company"].as_str().unwrap(),
                a["stage"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(
        stages,
        ["Zzalpha rejected", "Zzgamma offer", "Zzdelta applied"]
    );
    let evidence = rows("work/evidence.jsonl");
    assert_eq!(evidence.len(), 2);
    for row in evidence {
        assert_eq!(row["origin"], "notion");
        assert!(row["tags"]
            .as_array()
            .unwrap()
            .contains(&json!("leadership")));
        assert!(row["at"].as_str().unwrap().ends_with("+00:00"), "{row}");
    }
    let yaml = |name: &str| {
        careerbrew_setup::value::from_canon(
            &careerbrew_vault::json_yaml::yaml_read(&read(name)).unwrap(),
        )
    };
    let profile = yaml("profile.yaml");
    for (skill, rating) in [("python", 4), ("typescript", 3), ("graphql", 4)] {
        assert_eq!(profile["skills"][skill], rating);
    }
    let terms = read("sensitive-terms.txt");
    for term in ["Qqperson", "Zzlegacy"] {
        assert!(terms.lines().any(|line| line == term));
    }
    let board: Vec<Value> = serde_json::from_str(&read("jobs/notion-board.json")).unwrap();
    assert_eq!(
        board
            .iter()
            .map(|job| job["company"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Zzalpha", "Zzbeta", "Zzgamma", "Zzdelta"]
    );
    let pages: Vec<Value> = serde_json::from_str(&read("library/notion/index.json")).unwrap();
    for section in ["career", "how-to", "plan", "past-job"] {
        assert!(pages.iter().any(|p| p["section"] == section));
    }
    assert!(pages
        .iter()
        .any(|p| p["id"] == "st1" && p["section"] == "story"));
    assert!(strategy(3).contains("sample step"));
    let jobs: Vec<_> = pages.iter().filter(|p| p["section"] == "job").collect();
    assert_eq!(jobs.len(), 2);
    for title in ["Zzalpha: Sample role A", "Zzgamma: Sample role C"] {
        assert!(jobs
            .iter()
            .any(|p| p["title"] == title
                && p["status"].as_str().is_some_and(|stage| !stage.is_empty())));
    }
    let verify =
        || {
            let stories = yaml("prep/stories.yaml");
            assert_eq!(stories["stories"].as_array().unwrap().len(), 1);
            assert_eq!(stories["stories"][0]["title"], "Sample story one");
            let deck = yaml("tutor/decks/notion.yaml");
            let cards = deck["cards"].as_array().unwrap();
            assert_eq!(cards.len(), 4);
            assert!(cards.iter().any(|card| card["id"] == "notion-f1"
                && card["question"] == "What is a ^heap? Why useMemo?"));
        };
    verify();
    let native = |args: &[&str]| {
        let out = observe_current(&h, args, &Side::Native);
        assert_eq!(out.code, Some(0), "{out:?}");
        out.stdout
    };
    native(&["cards", "grade", "notion-f1", "good"]);
    let saved = || {
        [
            "jobs/applications.jsonl",
            "work/evidence.jsonl",
            "tutor/card-reviews.jsonl",
        ]
        .map(rows)
    };
    let before = saved();
    native(&["import", "notion"]);
    assert_eq!(saved(), before);
    verify();
    assert!(native(&["cards", "stats"]).contains("reviewed today 1 "));

    // A lost deck fails the check.
    fs::remove_dir_all(h.data.join("tutor/decks")).unwrap();
    let check = observe_current(&h, &["import", "notion", "--check"], &Side::Native);
    assert_eq!(check.code, Some(1), "{}", check.stdout);
    assert!(check.stdout.contains("flashcards 0/4"), "{}", check.stdout);
}

#[test]
fn a_fresh_import_creates_the_profile_and_discounts_empty_cards() {
    strict("2025-01-01T09:00:00+00:00");
    let h = notion("a6-notion-empty");
    restore(&h);
    let profile = h.data.join("profile.yaml");
    fs::remove_file(&profile).unwrap();
    for name in ["flashcards", "manifest"] {
        let file = h.data.join(format!("imports/notion/{name}.json"));
        let mut data: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        if name == "flashcards" {
            data.as_array_mut()
                .unwrap()
                .push(json!({"id":"blank","question":"","answer":"","tags":[]}));
        } else {
            data["counts"]["flashcards"] = json!(5);
        }
        fs::write(file, data.to_string()).unwrap();
    }
    for args in [&["import", "notion"][..], &["import", "notion", "--check"]] {
        let out = observe_current(&h, args, &Side::Native);
        assert_eq!(out.code, Some(0), "{out:?}");
        assert!(out.stdout.contains("blank cards skipped: 1"), "{out:?}");
        if args.len() == 2 {
            assert!(out.stdout.contains("cards in the notion deck: 4 "));
        }
    }
    let saved = careerbrew_setup::value::from_canon(
        &careerbrew_vault::json_yaml::yaml_read(&fs::read_to_string(profile).unwrap()).unwrap(),
    );
    for field in ["name", "current_level", "sensitive"] {
        assert!(saved.get(field).is_some());
    }
    assert_eq!(saved["skills"]["graphql"], 4);
}

/// Native stops on a manifest whose counts differ, as Python does
/// (`step_notion_damaged.rs` compares the whole answer).
#[test]
fn a_notion_manifest_with_other_counts_imports_nothing() {
    strict("2025-01-01T09:00:00+00:00");
    let h = notion("a6-notion-counts");
    restore(&h);
    let path = h.data.join("imports/notion/manifest.json");
    let mut manifest: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    manifest["counts"]["jobs"] = json!(99);
    fs::write(&path, manifest.to_string()).unwrap();
    let profile = fs::read(h.data.join("profile.yaml")).unwrap();
    let mut command = std::process::Command::new(BIN);
    base(command.args(["import", "notion"]), &h);
    let got = command.output().unwrap();
    let said = String::from_utf8_lossy(&got.stdout);
    assert_eq!(got.status.code(), Some(2), "{said}");
    assert!(said.contains("jobs: manifest says 99, file has "), "{said}");
    assert_eq!(fs::read(h.data.join("profile.yaml")).unwrap(), profile);
    assert!(!h.data.join("library").exists() && !h.data.join("jobs").exists());
}

/// The web servers and actions read the process environment, so every web
/// check of this file is in this one test.
#[test]
fn the_web_app_imports_shows_the_tree_and_closes_a_promise() {
    const NOW: &str = "2026-11-02T09:00:00+00:00";
    strict(NOW);
    // The owner proof expires by the real clock.
    let token = format!(
        r#"{{"token": "{}", "created": "{}"}}"#,
        "a".repeat(43),
        chrono::Utc::now().to_rfc3339()
    );
    let events = "{\"id\": \"slack:D1:2\", \"source\": \"slack\", \"kind\": \"dm\", \
        \"at\": \"2026-11-02T08:05:00Z\", \"title\": \"You wrote in a DM\", \"actor\": \"me\", \
        \"thread\": \"slack:D1\", \"text\": \"I'll look into the timeout.\"}\n";
    let h = home(
        "a6-web",
        &[],
        &[PLAIN, ZONE_ONLY],
        &[("in/events.jsonl", events.as_bytes())],
    );
    restore(&h);
    // Written after the setup: the time in it is no input of a recorded case.
    fs::create_dir_all(h.data.join("day")).unwrap();
    fs::write(h.data.join("day/web-token.json"), token).unwrap();
    for (key, value) in [
        ("HOME", h.home.as_os_str()),
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(h.data.as_os_str()),
        ),
        ("CAREERBREW_KEY_FILE", std::ffi::OsStr::new(&h.key)),
        ("CAREERBREW_NOW", std::ffi::OsStr::new(NOW)),
        ("CAREERBREW_NATIVE_BIN", std::ffi::OsStr::new(common::BIN)),
    ] {
        std::env::set_var(key, value);
    }
    let action = |name: &str, body: Value| {
        careerbrew_web::actions_run::post(&format!("/api/actions/{name}"), &body)
            .expect("an action of this server")
    };
    let source = repo().join(SHEET);
    let (status, message) =
        action("work.project.import", json!({"values":{"source":source}})).unwrap_err();
    assert!(status == 400 && message.contains("confirm"), "{message}");
    assert!(!h.data.join("work/projects.yaml").exists());
    let values = json!({"source": source.to_str().unwrap(), "dry_run": true});
    let (status, message) = action("work.project.import", json!({"values": values})).unwrap_err();
    assert!(status == 400 && message.contains("confirm"), "{message}");
    let dry = action(
        "work.project.import",
        json!({"values": values, "confirm": true}),
    );
    let dry = careerbrew_web::json::dumps(&dry.unwrap());
    assert!(
        serde_json::from_str::<Value>(&dry).unwrap()["exit"] == 0
            && dry.contains("6 row(s): 6 added")
            && dry.contains("nothing written"),
        "{dry}"
    );
    assert!(!h.data.join("work/projects.yaml").exists());

    assert!(
        observe_current(&h, &["work", "project", "import", SHEET], &Side::Native).code == Some(0)
    );
    let shown = action("work.project.show", json!({"values": {"name": "billing"}}));
    let shown = careerbrew_web::json::dumps(&shown.unwrap());
    assert!(shown.contains("title: Billing revamp"), "{shown}");
    assert_eq!(
        get(&h, "/api/work")["projects"],
        view(&h, "work")["projects"]
    );

    let added = observe_current(
        &h,
        &["work", "feed", "add", &data(&h, "in/events.jsonl")],
        &Side::Native,
    );
    assert_eq!(added.code, Some(0), "{}", added.stdout);
    let open = get(&h, "/api/promises");
    assert_eq!(open, view(&h, "promises_view"));
    let name = careerbrew_projects::promises::name_for("slack:D1:2");
    assert_eq!(open["promises"][0]["name"], name.as_str());
    let done = observe_current(&h, &["work", "promise", "done", &name], &Side::Native);
    assert_eq!(done.code, Some(0), "{}", done.stdout);
    assert_eq!(get(&h, "/api/promises")["promises"], json!([]));

    // Imported dates do not break Today.
    let h = notion("a6-notion-today");
    restore(&h);
    for (key, value) in [
        ("HOME", &h.home),
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&h.data),
        ),
    ] {
        std::env::set_var(key, value);
    }
    std::env::set_var("CAREERBREW_KEY_FILE", &h.key);
    let imported = observe_current(&h, &["import", "notion"], &Side::Native);
    assert_eq!(imported.code, Some(0), "{}", imported.stdout);
    assert!(get(&h, "/api/today").is_object());
}

#[test]
fn a_promise_that_cannot_be_saved_keeps_the_feed_events() {
    const NOW: &str = "2026-11-02T09:00:00+00:00";
    strict(NOW);
    let row = |i: u8| {
        format!(
            "{{\"id\": \"slack:D1:{i}\", \"source\": \"slack\", \"kind\": \"dm\", \
             \"at\": \"2026-11-02T08:0{i}:00Z\", \"title\": \"You wrote in a DM\", \
             \"actor\": \"me\", \"thread\": \"slack:D1:{i}\", \"text\": \"I'll send note {i} today\"}}\n"
        )
    };
    let events = row(1) + &row(2);
    // `projects` is a number, so no promise can be added.
    let h = home(
        "a6-promise-broken",
        &[],
        &[PLAIN, ZONE_ONLY, ("work/projects.yaml", "projects: 3\n")],
        &[("in/events.jsonl", events.as_bytes())],
    );
    let file = data(&h, "in/events.jsonl");
    let add = vec!["work".to_owned(), "feed".into(), "add".into(), file];
    let seen = chain(&h, &at(NOW, &[add, argv("work feed show")]));
    assert!(seen[2].to_string().contains("typeerror"), "{seen}");
}

#[test]
fn a_promise_stays_out_of_the_questions_and_the_cycle_has_three_steps() {
    const NOW: &str = "2026-11-02T09:00:00+00:00";
    strict(NOW);
    let events = "{\"id\": \"slack:D1:2\", \"source\": \"slack\", \"kind\": \"dm\", \
        \"at\": \"2026-11-02T08:05:00Z\", \"title\": \"You wrote in a DM\", \"actor\": \"me\", \
        \"thread\": \"slack:D1\", \"text\": \"I'll look into the timeout.\"}\n";
    let h = home(
        "a6-promise-inbox",
        &[],
        &[PLAIN, ZONE_ONLY],
        &[("in/events.jsonl", events.as_bytes())],
    );
    let file = data(&h, "in/events.jsonl");
    let add = vec!["work".to_owned(), "feed".into(), "add".into(), file];
    let name = careerbrew_projects::promises::name_for("slack:D1:2");
    let send = argv(&format!("work promise step {name} send x"));
    let seen = chain(&h, &at(NOW, &[add, send, argv("day inbox")]));
    assert!(!seen[0][2][1].to_string().contains("memory"), "{seen}");
}

#[test]
fn step_times_build_a_history_that_flags_a_slow_run() {
    const STEPS: &str = "timezone: Etc/UTC\nwork_checkouts: []\nwork_steps: [/standup, /deploy]\n";
    strict("2026-10-23T09:00:00+00:00");
    let mut h = home("a6-history", &[], &[PLAIN, ("settings.yaml", STEPS)], &[]);
    day_home::day_tools(&mut h);
    let clocks: Vec<String> = [
        ("23", "09:00"),
        ("23", "09:05"),
        ("24", "09:00"),
        ("24", "09:06"),
        ("26", "09:00"),
        ("26", "09:04"),
        ("27", "09:00"),
        ("27", "09:50"),
        ("27", "09:00"),
        ("27", "09:09"),
        ("27", "09:00"),
        ("27", "09:12"),
        ("28", "09:00"),
        ("28", "09:18"),
        ("28", "09:00"),
        ("28", "09:03"),
        ("28", "11:00"),
        ("28", "12:00"),
    ]
    .iter()
    .map(|(day, time)| format!("2026-10-{day}T{time}:00+00:00"))
    .collect();
    let ends: [(&str, &[&str]); 8] = [
        ("/standup", &["done"]),
        ("/standup", &["done"]),
        ("/standup", &["done"]),
        ("/standup", &["failed", "--error-class", "tool"]),
        ("/deploy", &["failed", "--error-class", "network"]),
        ("/deploy", &["done", "--summary", "zq-canary"]),
        ("/standup", &["done", "--summary", "zq-canary"]),
        ("/deploy", &["failed", "--error-class", "network"]),
    ];
    // The run of the 1st is outside the week that the history is asked for.
    let mut commands = vec![
        (
            "2026-10-01T09:00:00+00:00",
            argv("day update /standup --status running"),
        ),
        (
            "2026-10-01T09:02:00+00:00",
            argv("day update /standup --status done"),
        ),
    ];
    for (n, (step, end)) in ends.iter().enumerate() {
        let update = argv(&format!("day update {step} --status"));
        commands.push((
            clocks[2 * n].as_str(),
            [update.clone(), vec!["running".into()]].concat(),
        ));
        let end = end.iter().map(|a| a.to_string()).collect();
        commands.push((clocks[2 * n + 1].as_str(), [update, end].concat()));
    }
    let (late, noon) = (clocks[16].as_str(), clocks[17].as_str());
    commands.extend(at(
        late,
        &[
            argv("day update /standup --summary posted"),
            argv("day run --json"),
            argv("day render"),
            argv("report latest --json"),
        ],
    ));
    commands.extend(at(
        noon,
        &[
            argv("day history --json --days 7"),
            argv("day history"),
            argv("config set work_slow_percent 400"),
            argv("day run --json"),
            argv("day update /standup --status running"),
            argv("day run --json"),
        ],
    ));
    chain(&h, &commands);
    let path = h.data.join("day/work-history.json");
    let mut history: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let deploy = &history["days"]["2026-10-27"]["/deploy"];
    assert_eq!(deploy, &json!({"seconds":720, "status":"done"}));
    // The recorded week ties on failures. Put the alphabetically later step first.
    history["days"]["2026-10-26"]["/standup"] = json!({"seconds":240,"status":"failed"});
    fs::write(path, history.to_string()).unwrap();
    // The day file wins over the index (#3131), so it says the same.
    let path = h.data.join("day/work-2026-10-26.json");
    let mut day: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let rows = day["rows"].as_array_mut().unwrap();
    let standup = rows.iter_mut().find(|row| row["step"] == "/standup");
    standup.unwrap()["status"] = json!("failed");
    fs::write(path, day.to_string()).unwrap();
    let got = observe_current(
        &h,
        &["day", "history", "--json", "--days", "7"],
        &Side::Native,
    );
    assert_eq!(got.code, Some(0), "{got:?}");
    let report: Value = serde_json::from_str(&got.stdout).unwrap();
    assert_eq!(report["steps"][0]["step"], "/standup");
    assert_eq!(report["steps"][0]["failed"], 2);
    assert_eq!(report["steps"][1]["failed"], 1);
}

#[test]
fn a_step_that_never_ran_or_timed_out_or_has_little_history_is_kept_so() {
    const STEPS: &str = "timezone: Etc/UTC\nwork_checkouts: []\nwork_steps:\n- {step: /slow, timeout: 5}\n- /deploy\n";
    let at_ = |day: u8, time: &str| format!("2026-10-{day}T{time}:00+00:00");
    let clocks = [
        at_(26, "09:00"),
        at_(26, "09:01"),
        at_(27, "09:00"),
        at_(27, "09:01"),
    ];
    let more = [
        at_(28, "09:00"),
        at_(28, "09:06"),
        at_(28, "09:12"),
        at_(28, "09:30"),
    ];
    strict(&clocks[0]);
    let mut h = home("a6-little", &[], &[("settings.yaml", STEPS)], &[]);
    day_home::day_tools(&mut h);
    let run = argv("day update /slow --status running");
    let done = argv("day update /slow --status done");
    // Two earlier runs of one minute: too few for a median.
    let mut commands = vec![
        (clocks[0].as_str(), run.clone()),
        (clocks[1].as_str(), done.clone()),
        (clocks[2].as_str(), run.clone()),
        (clocks[3].as_str(), done),
    ];
    let mut ask = argv("day update /deploy --status blocked --needs-you");
    ask.push("pick a slot".into());
    commands.push((more[0].as_str(), ask));
    commands.push((more[0].as_str(), run.clone()));
    commands.push((more[1].as_str(), argv("day check")));
    commands.push((more[1].as_str(), run));
    commands.push((more[2].as_str(), argv("day check")));
    commands.extend(at(
        &more[3],
        &[
            argv("day run --json"),
            argv("day render"),
            argv("day history --json"),
        ],
    ));
    // A third done run of 30 minutes: two earlier runs make no median.
    let last = [at_(29, "09:00"), at_(29, "09:30")];
    commands.push((last[0].as_str(), argv("day update /slow --status running")));
    commands.push((last[1].as_str(), argv("day update /slow --status done")));
    commands.push((last[1].as_str(), argv("day run --json")));
    chain(&h, &commands);
    let raw = fs::read(h.data.join("day/work-history.json")).unwrap();
    assert!(raw.starts_with(careerbrew_vault::MAGIC));
    assert!(!raw.windows(5).any(|part| part == b"/slow"));
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), create)
    };
    let saved = careerbrew_vault::store::Store::new(&h.data, true, &keys)
        .read_text(&h.data.join("day/work-history.json"), None, false)
        .unwrap()
        .unwrap();
    let history: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        history["days"]["2026-10-28"]["/slow"],
        json!({"seconds":360,"status":"failed"})
    );
}

#[test]
fn a_plugin_step_name_is_a_label_in_the_history() {
    const NOW: &str = "2026-10-28T09:00:00+00:00";
    strict(NOW);
    let manifest =
        "name: hist\nversion: '1'\nwork_steps:\n- {step: /zq-timing-canary-3, scope: s}\n";
    let lock = r#"{"plugins":{"hist":{"name":"hist","version":"1","origin":"plugin:hist"}}}"#;
    let h = home(
        "a6-plugin-history",
        &[],
        &[PLAIN, ZONE_ONLY],
        &[
            ("plugins.lock.json", lock.as_bytes()),
            ("plugins/hist/careerbrew-plugin.yaml", manifest.as_bytes()),
        ],
    );
    let mut commands = Vec::new();
    for step in ["/zq-timing-canary-3", "/careerbrew"] {
        for status in ["running", "done"] {
            commands.push((NOW, argv(&format!("day update {step} --status {status}"))));
        }
    }
    commands.push((NOW, argv("day history --json")));
    // A page with no earlier day still shows the time of a step.
    commands.push((NOW, argv("day render")));
    commands.push((NOW, argv("report latest --json")));
    let seen = chain(&h, &commands);
    let report = seen[0][6][1].as_str().unwrap();
    assert!(report.contains("took 0 s"), "{report}");
    let history = seen[0][4][1].as_str().unwrap();
    assert!(
        !history.contains("canary") && history.contains("plugin:hist step 1"),
        "{history}"
    );
}

#[test]
fn a_damaged_history_is_set_aside_and_an_old_day_is_dropped() {
    const NOW: &str = "2026-10-28T09:00:00+00:00";
    const HISTORY: &str = "day/work-history.json";
    strict(NOW);
    let mut h = home(
        "a6-damaged",
        &[],
        &[PLAIN, ZONE_ONLY],
        &[(HISTORY, b"not a vault file")],
    );
    day_home::day_tools(&mut h);
    let update = |status: &str| argv(&format!("day update /careerbrew --status {status}"));
    chain(
        &h,
        &at(
            NOW,
            &[
                update("running"),
                update("done"),
                argv("day run --json"),
                argv("day history --json"),
            ],
        ),
    );
    // A second damaged file in the same second keeps its own copy.
    let native = |status| {
        let args = ["day", "update", "/careerbrew", "--status", status];
        assert_eq!(observe_current(&h, &args, &Side::Native).code, Some(0));
    };
    fs::write(h.data.join(HISTORY), "a second unreadable file").unwrap();
    native("running");
    native("done");
    let mut aside: Vec<String> = fs::read_dir(h.data.join("day"))
        .unwrap()
        .map(Result::unwrap)
        .filter(|e| e.file_name().to_string_lossy().contains(".unreadable-"))
        .map(|e| fs::read_to_string(e.path()).unwrap())
        .collect();
    aside.sort();
    assert_eq!(aside, ["a second unreadable file", "not a vault file"]);
    // A history entry holds the seconds and the status, and no row text.
    let plain: Value =
        serde_json::from_str(&fs::read_to_string(h.data.join(HISTORY)).unwrap()).unwrap();
    let entry = plain["days"]["2026-10-28"]["/careerbrew"]
        .as_object()
        .unwrap();
    assert_eq!(
        entry.keys().collect::<Vec<_>>(),
        ["seconds", "status"],
        "{plain}"
    );

    // 130 earlier days: the next finished step keeps the newest 120.
    let days: serde_json::Map<String, Value> = (1..=130)
        .map(|n| {
            let day = chrono::NaiveDate::from_ymd_opt(2026, 10, 1).unwrap() - chrono::Days::new(n);
            (
                day.to_string(),
                json!({"/careerbrew": {"seconds": 60, "status": "done"}}),
            )
        })
        .collect();
    fs::write(h.data.join(HISTORY), json!({"days": days}).to_string()).unwrap();
    native("running");
    native("done");
    let saved: Value =
        serde_json::from_str(&fs::read_to_string(h.data.join(HISTORY)).unwrap()).unwrap();
    let kept = saved["days"].as_object().unwrap();
    assert_eq!(kept.len(), 120);
    let mut newest = days.keys().rev().take(119).collect::<Vec<_>>();
    newest.reverse();
    assert_eq!(kept.keys().take(119).collect::<Vec<_>>(), newest);
    assert!(kept.contains_key("2026-10-28"));

    // Python writes over a day that is not a mapping. Native refuses (ledger).
    fs::write(h.data.join(HISTORY), r#"{"days": {"2026-10-27": "junk"}}"#).unwrap();
    let done = ["day", "update", "/careerbrew", "--status", "done"];
    refused_unwritten(&h, &done, HISTORY);
}

#[test]
fn a_day_that_is_not_a_mapping_is_left_out_of_the_history() {
    const NOW: &str = "2026-10-28T09:00:00+00:00";
    const DAYS: &str = r#"{"days": {"2026-10-27": "junk",
        "2026-10-28": {"/careerbrew": {"seconds": 240, "status": "done"}}}}"#;
    strict(NOW);
    let h = home(
        "a6-junk-day",
        &[],
        &[PLAIN, ZONE_ONLY],
        &[("day/work-history.json", DAYS.as_bytes())],
    );
    chain(&h, &at(NOW, &[argv("day history --json")]));
}

/// Python stops on a history that it cannot open, before it writes. Native
/// hands over (ledger).
#[test]
fn a_history_that_cannot_be_opened_changes_no_file() {
    strict("2026-10-28T09:00:00+00:00");
    let h = home("a6-history-folder", &[], &[PLAIN, ZONE_ONLY], &[]);
    restore(&h);
    let history = h.data.join("day/work-history.json");
    fs::create_dir_all(&history).unwrap();
    let files = || {
        let mut names: Vec<String> = fs::read_dir(h.data.join("day"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    let update = ["day", "update", "/careerbrew", "--status", "done"];
    let seen = observe_current(&h, &update, &Side::Native);
    assert_eq!(seen.code, Some(64), "{}", seen.stdout);
    assert_eq!(files(), ["work-history.json"]);
    assert!(history.is_dir());
    // The same command is served without the folder.
    fs::remove_dir(&history).unwrap();
    let seen = observe_current(&h, &update, &Side::Native);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
}

/// Python reads a false `projects` value as no project, and saves the promise.
#[test]
fn a_false_projects_value_takes_the_promise() {
    const NOW: &str = "2026-11-02T09:00:00+00:00";
    strict(NOW);
    let events = "{\"id\": \"slack:D1:2\", \"source\": \"slack\", \"kind\": \"dm\", \
        \"at\": \"2026-11-02T08:05:00Z\", \"title\": \"You wrote in a DM\", \"actor\": \"me\", \
        \"thread\": \"slack:D1\", \"text\": \"I'll look into the timeout.\"}\n";
    let name = careerbrew_projects::promises::name_for("slack:D1:2");
    let cases: [(&str, &[(&str, &str)]); 4] = [
        (
            "a6-projects-list",
            &[PLAIN, ZONE_ONLY, ("work/projects.yaml", "projects: []\n")],
        ),
        (
            "a6-projects-false",
            &[
                PLAIN,
                ZONE_ONLY,
                ("work/projects.yaml", "projects: false\n"),
            ],
        ),
        (
            "a6-projects-zero",
            &[PLAIN, ZONE_ONLY, ("work/projects.yaml", "projects: 0\n")],
        ),
        (
            "a6-projects-text",
            &[PLAIN, ZONE_ONLY, ("work/projects.yaml", "projects: ''\n")],
        ),
    ];
    for (id, files) in cases {
        let files: &'static [(&str, &str)] = Box::leak(files.to_vec().into_boxed_slice());
        let h = home(id, &[], files, &[("in/events.jsonl", events.as_bytes())]);
        restore(&h);
        let file = data(&h, "in/events.jsonl");
        let added = observe_current(&h, &["work", "feed", "add", &file], &Side::Native);
        assert_eq!(added.code, Some(0), "{id}: {}", added.stdout);
        let saved = records(&h);
        assert!(
            saved["projects"][&name]["promise"].is_object(),
            "{id}: {saved}"
        );
    }
}
