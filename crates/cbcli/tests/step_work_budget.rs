//! US-3160. A made-up local viewer, never the owner's archive.
mod common;
#[path = "common/day_home.rs"]
mod day_home;
use common::{native_command, Home, Setup};
use std::fs;

const KEY: &str = "work_daily_budget";
const BAD: &str = "its answer cannot be read";
const TODAY: &str = "2026-11-20";

fn setup() -> Home {
    common::strict("2026-11-20T09:00:00");
    let mut h = common::prepare_setup(&Setup {
        id: "work-budget",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    day_home::day_tools(&mut h);
    h
}

fn viewer(h: &mut Home, script: &str) {
    let body = format!(
        r#"echo "$AGENTSVIEW_NO_DAEMON $*" >> "$HOME/calls"
echo SyntheticBranch >&2
{script}"#
    );
    common::fake_tools(h, &[("agentsview", &body)]);
    fs::copy(
        h._dir.path().join("fake-bin/agentsview"),
        h.data.with_file_name("fake-agentsview"),
    )
    .unwrap();
}

fn config(h: &Home, args: &[&str], ok: bool) {
    let out = native_command(h, args).output().unwrap();
    assert_eq!(out.status.success(), ok, "{out:?}");
    assert_ne!(out.status.code(), Some(64));
}

fn brief(h: &Home, legacy: bool) -> String {
    let out = native_command(h, &["work", "brief"])
        .env("CAREERBREW_WORK_LEGACY", if legacy { "1" } else { "0" })
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    for stream in [&text[..], &String::from_utf8_lossy(&out.stderr)] {
        assert!(!stream.contains("SyntheticBranch"));
    }
    assert!(text.chars().count() <= 4000);
    assert!(
        text.contains(if legacy {
            "Legacy:"
        } else {
            "Root: $(careerbrew where)"
        }),
        "{text}"
    );
    text
}

fn row(cost: &str) -> String {
    format!(r#"{{"date":"{TODAY}","totalCost":{{"microdollars":{cost}}}}}"#)
}

fn report(rows: &str) -> String {
    format!(r#"echo '{{"project":"SyntheticBranch","daily":[{rows}]}}'"#)
}

fn check(script: Option<&str>, expected: &str) {
    let mut h = setup();
    config(&h, &["config", "set", KEY, "100"], true);
    if let Some(body) = script {
        viewer(&mut h, body);
    }
    let text = brief(&h, false);
    let line = text
        .lines()
        .filter(|s| s.starts_with("Daily AI budget"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(line, expected, "{text}");
    if script.is_some() {
        assert_eq!(fs::read_to_string(h.home.join("calls")).unwrap(),
            format!("1 report usage daily --since {TODAY} --until {TODAY} --timezone Etc/UTC --local --no-sync --offline --json\n"));
    }
}

#[test]
fn threshold_and_dates() {
    let yesterday = r#"{"date":"2026-11-19","totalCost":{"microdollars":500000000}}"#;
    for rows in [
        String::new(),
        yesterday.into(),
        format!("{yesterday},{}", row("10000000")),
        row("79999999"),
    ] {
        check(Some(&report(&rows)), "");
    }
    for (rows, n) in [
        (row("80000000"), 80),
        (row("104000000"), 104),
        (row("104999999"), 104),
        (format!("{},{}", row("40000000"), row("40000000")), 80),
    ] {
        let expected = format!("Daily AI budget: ${n} of $100 used today ({n}%) at list prices. Tell the owner once today.");
        check(Some(&report(&rows)), &expected);
    }
}

#[test]
fn unknown_preserves_the_brief() {
    let unknown = |reason: &str| {
        format!("Daily AI budget: today's cost is unknown ({reason}). Check agentsview.")
    };
    check(None, &unknown("the program is missing"));
    check(
        Some("exec /bin/sleep 1.8"),
        &unknown("it did not answer in time"),
    );
    for script in [
        "exit 1".into(),
        "echo broken".into(),
        "echo '{}'".into(),
        r#"echo '{"daily":{}}'"#.into(),
        report(&format!(r#"{{"date":"{TODAY}"}}"#)),
        report(&row("-1")),
        report(&row("\"1\"")),
        report(&row("1.5")),
    ] {
        check(Some(&script), &unknown(BAD));
    }
}

#[test]
fn disabled_and_legacy_never_start_the_viewer() {
    let mut h = setup();
    let original = brief(&h, false);
    assert!(!original.contains("Daily AI budget"));
    viewer(&mut h, "exit 1");
    assert_eq!(brief(&h, false), original);
    for invalid in ["-1", "100001", "abc"] {
        config(&h, &["config", "set", KEY, invalid], false);
    }
    config(&h, &["config", "set", KEY, "0"], true);
    assert_eq!(brief(&h, false), original);
    config(&h, &["config", "set", KEY, "100000"], true);
    assert!(!brief(&h, true).contains("Daily AI budget"));
    config(&h, &["config", "unset", KEY], true);
    assert_eq!(brief(&h, false), original);
    assert!(!h.home.join("calls").exists());
}

#[test]
fn long_plan_keeps_warning_before_alerts_and_hides_terms() {
    let mut h = setup();
    let settings = h.data.join("settings.yaml");
    fs::write(&settings, "{}\n").unwrap();
    config(&h, &["config", "set", KEY, "2000"], true);
    let steps = (0..30)
        .map(|i| {
            format!(
                "- step: /synthetic-{i:052}\n  about: {}\n",
                "syntheticword".repeat(240)
            )
        })
        .collect::<String>();
    let saved = fs::read_to_string(&settings).unwrap();
    fs::write(settings, format!("{saved}\nwork_steps:\n{steps}")).unwrap();
    fs::write(h.data.join("sensitive-terms.txt"), "Dashboards\n").unwrap();
    fs::create_dir_all(h.data.join("day")).unwrap();
    fs::write(
        h.data.join(format!("day/work-{TODAY}.json")),
        r#"{"day":"2026-11-20","questions":[{"id":"q1","step":"/one","text":"Which choice?"}]}"#,
    )
    .unwrap();
    viewer(&mut h, &report(&row("1600000000")));
    let text = brief(&h, false);
    let warning = "Daily AI budget: $1,600 of $2,000 used today (80%) at list prices. Tell the owner once today.";
    assert!(text.find(warning).unwrap() < text.find("Questions (1)").unwrap());
    assert!(text.contains("Details omitted.") && !text.contains("Dashboards"));
    assert!(!fs::read_to_string(h.home.join("calls"))
        .unwrap()
        .contains("--timezone"));
}
