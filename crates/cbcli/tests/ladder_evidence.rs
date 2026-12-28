//! Promotion matching and the owner-only PM grade (#5, #6, #9, #216).
use careerbrew_career::{evidence, ladder_grade, promo};
use careerbrew_day::pm_report;
use careerbrew_setup::value::{from_canon, to_canon};
use serde_json::{json, Value};
use std::{collections::BTreeSet, fs, path::Path, process::Command};

const BASE: &str = "generic-swe";
const LEVEL: &str = "senior";
const DAY: &str = "2026-10-21";

fn cli(args: &[&str], code: i32) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(code), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn keywords() {
    let matches = |title: &str, words: &[&str]| {
        promo::matches(
            &json!({"title": title}),
            &json!({"signals":{"keywords":words,"tags":[]}}),
        )
    };
    assert!(!matches("fix: fail fast on decision", &["ai", "ci"]));
    assert!(matches("feat: AI ranking", &["ai"]));
    assert!(matches("Lead the database migration", &["migrat*"]));
    assert!(!matches("Lead the database migration", &["migrat"]));
    assert!(matches("Ported the parser to C++", &["c++"]));
    assert!(matches("Moved the API to .NET 8", &[".net"]));
}

fn levels() {
    let dims = ladder_grade::levels(BASE, LEVEL).unwrap();
    let delivery = dims.iter().find(|d| d["id"] == "delivery").unwrap();
    assert!(delivery["description"]
        .as_str()
        .unwrap()
        .starts_with("Ships multi-week"));
    for key in ["looks_like", "doesnt_look_like"] {
        assert!(!delivery[key].as_array().unwrap().is_empty());
    }
    let ids = |rows: &[Value]| {
        rows.iter()
            .map(|r| r["id"].as_str().unwrap().to_owned())
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(
        ids(&dims),
        ids(promo::ladders().unwrap()[BASE]["competencies"]
            .as_array()
            .unwrap())
    );
    assert_eq!(
        ladder_grade::levels(BASE, "wizard").unwrap_err().class,
        "LadderError"
    );
    let staff: Value =
        serde_json::from_str(&cli(&["ladder", "levels", "--level", "staff", "--json"], 0)).unwrap();
    assert_eq!(staff["level"], "staff");
    assert!(!staff["dimensions"].as_array().unwrap().is_empty());
    assert!(cli(&["ladder", "levels", "--ladder", "nope"], 2).contains("breaks US-88"));
}

fn grade() {
    let lines = [
        "Checkout: shipped the synthetic retry; fixed a flaky test.",
        "Search: wrote a design doc for the synthetic index.",
        "Billing: fixed the synthetic rounding.",
    ];
    let graded = ladder_grade::grade(&lines, BASE, LEVEL).unwrap();
    let coverage = graded["coverage"].as_array().unwrap();
    for (id, expected) in [
        ("quality", "strong"),
        ("design", "some"),
        ("ownership", "none"),
    ] {
        assert_eq!(
            coverage.iter().find(|r| r["id"] == id).unwrap()["coverage"],
            expected
        );
    }
    let hints = graded["suggestions"].as_array().unwrap();
    let hint = |id: &str| hints.iter().find(|r| r["id"] == id);
    assert_eq!(hint("design").unwrap()["line"], lines[1]);
    assert!(hint("ownership").unwrap()["hint"]
        .as_str()
        .unwrap()
        .contains("no true fact fits"));
    assert!(hint("quality").is_none());
    let credit = || {
        promo::assess(BASE, LEVEL, &careerbrew_career::now().unwrap())
            .unwrap()
            .rows
            .into_iter()
            .find(|r| r.id == "design")
            .unwrap()
            .credit
    };
    let before = credit();
    assert_eq!(ladder_grade::record(&graded, DAY).unwrap(), 3);
    let saved = evidence::load().unwrap();
    assert_eq!(saved.len(), 3);
    assert_eq!(credit(), before + 1.0);
    assert_eq!(ladder_grade::record(&graded, DAY).unwrap(), 0);
    assert_eq!(evidence::load().unwrap(), saved);
    assert_eq!(credit(), before + 1.0);
}

fn ranking() {
    let task = |id: &str, title: &str| {
        to_canon(&json!({
            "id": id, "title":title, "impact":3, "urgency":3, "estimate_h":1, "competencies":[]
        }))
    };
    let title = "Write a design doc for the synthetic cache";
    // A tie would put the untagged rename first.
    let tasks = [
        task("t001", "Rename a synthetic variable"),
        task("t002", title),
    ];
    let ranked = careerbrew_projects::views::rank(
        &tasks,
        &[("design".into(), 1.0)],
        DAY.parse().unwrap(),
        &[],
        &Default::default(),
        &|title| {
            ladder_grade::dims_of(title, Some(BASE))
                .ok()?
                .iter()
                .map(|value| value.as_str().map(str::to_owned))
                .collect()
        },
    )
    .unwrap();
    let first = from_canon(&ranked[0]);
    assert_eq!(first["title"], title);
    assert_eq!(first["parts"]["ladder_dims"], json!(["design"]));
}

fn warnings() {
    for n in 0..10 {
        evidence::note(&format!("fix: bug {n}"), &[], "", None, &[]).unwrap();
    }
    evidence::note(
        "Mentored a new hire",
        &["leadership".to_owned()],
        "",
        None,
        &[],
    )
    .unwrap();
    let assessment = promo::assess(BASE, LEVEL, &careerbrew_career::now().unwrap()).unwrap();
    assert!(assessment.warnings.iter().any(|w| w.contains("quality")));
    assert!(!assessment.warnings.iter().any(|w| w.contains("leadership")));
    assert!(cli(&["work", "promo", "--level", LEVEL], 0).contains("warning:"));
}

fn imported(root: &Path) {
    let path = root.join("example.yaml");
    fs::write(
        &path,
        "id: t
levels: [senior]
competencies:
- id: d
  name: Delivery
  weight: 1
  signals: {tags: [delivery]}
  expect: {senior: 1}
  descriptions: {senior: Ships multi-team projects}
  examples:
    senior:
      looks_like: [Led a launch across teams]
      doesnt_look_like: [Only fixed own bugs]
",
    )
    .unwrap();
    cli(&["ladder", "import", path.to_str().unwrap()], 0);
    let assessment = promo::assess("t", LEVEL, &careerbrew_career::now().unwrap()).unwrap();
    let doc = fs::read_to_string(promo::write_doc(&assessment).unwrap()).unwrap();
    for text in [
        "Ships multi-team projects",
        "Led a launch across teams",
        "Only fixed own bugs",
    ] {
        assert!(doc.contains(text), "{text}");
    }
    let mut ladder = promo::ladders().unwrap().remove("t").unwrap();
    promo::validate_ladder(&ladder).unwrap();
    ladder["competencies"][0]["descriptions"] = json!("text");
    assert_eq!(
        promo::validate_ladder(&ladder).unwrap_err().class,
        "LadderError"
    );
}

fn private_grade(root: &Path) {
    fs::write(
        root.join("work/tasks.yaml"),
        "tasks:
- id: t001
  title: Write a design doc for the synthetic cache
  impact: 4
  urgency: 3
  estimate_h: 1
  status: open
  due: '2026-10-19'
",
    )
    .unwrap();
    let text = cli(&["day", "pm-grade", "--json"], 0);
    // Prove the title reached the draft before checking redaction.
    let shown =
        careerbrew_career::read_json(&root.join(format!("day/pm-shown-{DAY}.json")), Value::Null)
            .unwrap();
    assert!(shown["shown"].as_str().unwrap().contains("synthetic"));
    let agent: Value = serde_json::from_str(&text).unwrap();
    assert!(!agent["coverage"].as_array().unwrap().is_empty());
    assert!(!text.contains("synthetic"));
    let settings = pm_report::Settings {
        title: "Daily update",
        via: "email",
        to: "",
        slack_source: false,
        ladder: (BASE, LEVEL),
    };
    let day = json!({"day":DAY,"done":{},"details":{"planned":[
        {"task":"t001","title":"Write a design doc for the synthetic cache"}
    ]}});
    let owner = pm_report::report(root, &day, &settings, &[], &|_| true).unwrap();
    assert!(!owner["ladder"]["coverage"].as_array().unwrap().is_empty());
    assert!(!owner["body"].as_str().unwrap().contains("coverage"));
}

// Give each case its own process and home. The libraries read the process environment.
fn isolated(test: &str, check: impl FnOnce(&Path)) {
    if std::env::var("CB_LADDER_CASE").as_deref() == Ok(test) {
        check(&careerbrew_career::root().unwrap());
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("records");
    fs::create_dir_all(root.join("work")).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    fs::write(root.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test])
        .env_clear()
        .env("CB_LADDER_CASE", test)
        .env("HOME", home.path())
        .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root))
        .env("CAREERBREW_KEY_FILE", home.path().join("key"))
        .env("CAREERBREW_ENCRYPT", "off")
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", "2026-10-21T10:00:00")
        .env("TZ", "UTC")
        .env("DO_NOT_TRACK", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{output:?}"
    );
}

#[test]
fn matching_and_warnings() {
    isolated("matching_and_warnings", |_| {
        keywords();
        warnings();
    });
}

#[test]
fn imported_examples() {
    isolated("imported_examples", imported);
}

#[test]
fn grade_and_record() {
    isolated("grade_and_record", |_| {
        levels();
        ranking();
        grade();
    });
}

#[test]
fn coverage_without_line_text() {
    isolated("coverage_without_line_text", private_grade);
}
