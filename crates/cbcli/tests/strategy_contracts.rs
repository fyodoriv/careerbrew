//! Exercise job choices and report parsing with the native CLI in an empty home.
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

/// The 23 headings from the career-ops pin 1c5d53d7, with common field names.
const HEADINGS: [(&str, &str); 23] = [
    ("modes/oferta.md", "# Evaluation: {company} — {role}"),
    ("batch/batch-prompt.md", "# Evaluation: {company} — {role}"),
    (
        "batch/batch-prompt-match.md",
        "# Evaluation: {company} — {role}",
    ),
    ("modes/ar/fursah.md", "# Evaluation: {company} — {role}"),
    ("modes/da/oferta.md", "# Evaluering: {company} -- {role}"),
    ("modes/de/angebot.md", "# Bewertung: {company} — {role}"),
    ("modes/es/oferta.md", "# Evaluación: {company} — {role}"),
    ("modes/fr/offre.md", "# Evaluation : {company} -- {role}"),
    ("modes/hi/naukri.md", "# मूल्यांकन: {company} -- {role}"),
    ("modes/id/lowongan.md", "# Evaluasi: {company} -- {role}"),
    ("modes/it/annuncio.md", "# Valutazione: {company} -- {role}"),
    ("modes/ja/kyujin.md", "# Evaluation: {company} -- {role}"),
    ("modes/ko/gonggo.md", "# Evaluation : {company} -- {role}"),
    ("modes/nb/stilling.md", "# Evaluering: {company} -- {role}"),
    ("modes/nl/vacature.md", "# Evaluatie: {company} -- {role}"),
    ("modes/pl/oferta.md", "# Ocena: {company} -- {role}"),
    ("modes/pt/oferta.md", "# Avaliação: {company} — {role}"),
    ("modes/ru/oferta.md", "# Оценка: {company} — {role}"),
    (
        "modes/tr/is-ilani.md",
        "# Değerlendirme: {company} — {role}",
    ),
    ("modes/ua/oferta.md", "# Оцінка: {company} — {role}"),
    ("modes/vi/tuyen-dung.md", "# Evaluation: {company} — {role}"),
    ("modes/zh/oferta.md", "# Evaluation: {company} — {role}"),
    ("modes/zh-TW/oferta.md", "# 評估報告: {company} — {role}"),
];

fn home() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for path in ["career-ops/reports", "jobs", "empty-bin"] {
        fs::create_dir_all(dir.path().join(path)).unwrap();
    }
    fs::write(dir.path().join(".plaintext"), "").unwrap();
    dir
}

fn jobs(root: &Path, args: &[&str], expected: i32) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
    cmd.env_clear()
        .env("PATH", root.join("empty-bin"))
        .env("HOME", root)
        .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root))
        .env("CAREERBREW_EVENTS", "off")
        .env("DO_NOT_TRACK", "1")
        .env("CAREERBREW_NOW", "2026-12-07T10:00:00")
        .arg("jobs")
        .args(args);
    if let Some(zone) = std::env::var_os("TZ") {
        cmd.env("TZ", zone);
    }
    let out = cmd.output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(expected),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn report(root: &Path, name: &str, heading: &str, score: &str) {
    fs::write(
        root.join("career-ops/reports").join(name),
        format!("{heading}\n\n**Score:** {score}\n"),
    )
    .unwrap();
}

fn plan(root: &Path) -> Value {
    serde_json::from_str(&jobs(root, &["strategy", "--json"], 0)).unwrap()
}

fn picks(root: &Path) -> Value {
    let path = root.join("jobs/chosen.json");
    if !path.try_exists().unwrap() {
        return json!({});
    }
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn write_history(root: &Path, rows: &[Value]) {
    let text = rows.iter().map(|r| format!("{r}\n")).collect::<String>();
    fs::write(root.join("jobs/applications.jsonl"), text).unwrap();
}

#[test]
fn every_pinned_heading_keeps_its_role_and_score() {
    let dir = home();
    let root = dir.path();
    let render = |template: &str| {
        template
            .replace("{company}", "Fixture")
            .replace("{role}", "Staff Engineer")
    };
    for (source, template) in HEADINGS {
        report(root, "004-x.md", &render(template), "4.2/5");
        let strategy = plan(root);
        let rows = strategy["suggested"]["dream"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{source}");
        let row = &rows[0];
        assert_eq!(row["company"], "Fixture", "{source}");
        assert_eq!(row["title"], "Staff Engineer", "{source}");
        assert_eq!(row["want"], 84.0, "{source}");
        assert_eq!(row["posting_id"], "4", "{source}");
    }
    let (_, dutch) = HEADINGS
        .iter()
        .find(|(source, _)| *source == "modes/nl/vacature.md")
        .unwrap();
    report(root, "004-x.md", &render(dutch), "4.2/5");
    jobs(root, &["choose", "4", "target"], 0);
    assert_eq!(picks(root), json!({"4":"target"}));
}

#[test]
fn longer_separators_win_and_an_unspaced_hyphen_is_not_a_separator() {
    let dir = home();
    let root = dir.path();
    for (heading, name, title) in [
        (
            "# Evaluation: Fixture — Staff Engineer - Platform",
            "Fixture",
            "Staff Engineer - Platform",
        ),
        (
            "# Evaluatie: Fixture - A -- Engineer",
            "Fixture - A",
            "Engineer",
        ),
        (
            "# Evaluation: Fixture B - Staff Engineer",
            "Fixture B",
            "Staff Engineer",
        ),
    ] {
        report(root, "1-x.md", heading, "4.2/5");
        let strategy = plan(root);
        let row = &strategy["suggested"]["dream"][0];
        assert_eq!(row["company"], name);
        assert_eq!(row["title"], title);
    }
    report(root, "1-x.md", "# Evaluation: Fixture-A", "4.2/5");
    let refused = jobs(root, &["choose", "1", "target"], 1);
    assert!(refused.contains("unknown career-ops report"));
}

#[test]
fn stale_picks_are_explained_and_removed_without_losing_the_live_choice() {
    let dir = home();
    let root = dir.path();
    report(root, "002-x.md", "# Fixture — Engineer", "4.1/5");
    let legacy = "gh:Fixture:101";
    let selected = json!({"2":"target",(legacy):"dream"});
    fs::write(root.join("jobs/chosen.json"), selected.to_string()).unwrap();
    let before = plan(root);
    assert_eq!(before["chosen"], 1);
    assert_eq!(before["stale"], 1);
    let tier = before["tiers"]["target"].as_array().unwrap();
    assert_eq!(tier.len(), 1);
    assert_eq!(tier[0]["posting_id"], "2");
    let rendered = || fs::read_to_string(root.join("out/strategy.md")).unwrap();
    assert!(rendered().contains(&format!("careerbrew jobs unchoose {legacy}")));
    assert_eq!(picks(root), selected);
    jobs(root, &["unchoose", legacy], 0);
    assert_eq!(picks(root), json!({"2":"target"}));
    let after = plan(root);
    assert_eq!(after["chosen"], 1);
    assert_eq!(after["stale"], 0);
    assert!(!rendered().contains(legacy));
}

#[test]
fn unusable_choices_are_refused_before_writing() {
    let dir = home();
    let root = dir.path();
    let files = ["002-a-2026-12-01.md", "002-b-2026-12-02.md"];
    for (i, name) in files.iter().enumerate() {
        report(
            root,
            name,
            &format!("# Evaluation: Fixture {i} — Engineer"),
            "4.0/5",
        );
    }
    let refusal = jobs(root, &["choose", "2", "practice"], 1);
    for name in files {
        assert!(refusal.contains(name));
    }
    assert_eq!(picks(root), json!({}));
    assert!(plan(root)["steps"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v.as_str().unwrap().contains("share number 2")));
    report(root, "003-c.md", "# Fixture C — Engineer", "N/A");
    assert!(jobs(root, &["choose", "3", "dream"], 1).contains("no score"));
    assert_eq!(picks(root), json!({}));
    report(root, "004-d.md", "# Fixture D — Engineer", "4.0/5");
    write_history(
        root,
        &[json!({"company":"Fixture D","tier":"practice","stage":"screen","at":"2026-12-07"})],
    );
    assert!(jobs(root, &["choose", "4", "target"], 1).contains("used its interview loop"));
    assert_eq!(picks(root), json!({}));
}

#[test]
fn chosen_counts_only_visible_picks_and_the_summary_keeps_names_out() {
    let dir = home();
    let root = dir.path();
    report(root, "005-a.md", "# Fixture A — Engineer", "4.0/5");
    report(root, "006-b.md", "# Fixture B — Engineer", "4.0/5");
    jobs(root, &["choose", "5", "target"], 0);
    jobs(root, &["choose", "6", "practice"], 0);
    write_history(
        root,
        &[json!({"company":"Fixture A","tier":"target","stage":"onsite","at":"2026-12-07"})],
    );
    let strategy = plan(root);
    let shown: usize = strategy["tiers"]
        .as_object()
        .unwrap()
        .values()
        .map(|v| v.as_array().unwrap().len())
        .sum();
    assert_eq!(shown, 1);
    assert_eq!(strategy["chosen"], 1);

    let fresh = home();
    let root = fresh.path();
    report(root, "007-a.md", "# Fixture A — Engineer", "4.6/5");
    report(root, "008-b.md", "# Fixture B — Engineer", "3.8/5");
    let out = jobs(root, &["strategy"], 0);
    for expected in ["suggestions", "dream: 7 (Want 92.0)", "8 (Want 76.0)"] {
        assert!(out.contains(expected), "{expected}");
    }
    for forbidden in ["added as drill items", "gaps:", "Fixture A", "Fixture B"] {
        assert!(!out.contains(forbidden), "{forbidden}");
    }
}

#[test]
fn imported_history_never_displaces_the_newest_owner_tier() {
    let dir = home();
    let root = dir.path();
    let owner = json!({"company":"Fixture","tier":"practice","stage":"onsite","at":"2026-12-10T10:00:00+00:00","origin":"user"});
    for time in ["2026-11-01", "2026-12-12"] {
        let imported = json!({"company":"Fixture","tier":"history","stage":"applied","at":format!("{time}T10:00:00+00:00"),"origin":"notion"});
        for rows in [[&owner, &imported], [&imported, &owner]] {
            write_history(root, &rows.map(Clone::clone));
            assert_eq!(
                plan(root)["pass_rates"]["practice"],
                json!({"loops":1,"pass_rate":1.0})
            );
        }
    }
    let later = json!({"company":"Fixture","tier":"target","stage":"offer","at":"2026-12-11T10:00:00+00:00","origin":"user"});
    for rows in [[&owner, &later], [&later, &owner]] {
        write_history(root, &rows.map(Clone::clone));
        let strategy = plan(root);
        assert_eq!(strategy["pass_rates"]["target"]["loops"], 1);
        assert_eq!(strategy["pass_rates"]["practice"]["loops"], 0);
    }
}
