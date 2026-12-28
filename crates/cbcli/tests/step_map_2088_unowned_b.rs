//! Recorded command answers for the second group of unassigned unit tests.

mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{observe, strict, Home, Setup, Side};
use oracle::{answer, prepare_setup, result, start};

const NOW: &str = "2026-10-30T12:00:00+00:00";
const PRIVATE_DRAFT: &str = "synthetic-private-line: no action needed.";
const PLAIN: (&str, &str) = (".plaintext", "");
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");

fn same(home: &Home, args: &[&str], key: &str) {
    let want = answer(key, start(home, args), || {
        result(&observe(home, args, &Side::Python))
    });
    let native = observe(home, args, &Side::Native);
    assert_ne!(native.code, Some(64), "{key}: {native:?}");
    if key == "unknown company guide" {
        // Intentional difference (#784): the default loop holds only the steps
        // that more than half of the sourced companies use, and says so. The
        // recorded guide holds team matching, which 2 of 5 use.
        let got = result(&native);
        for part in ["code", "events"] {
            assert_eq!(got[part], want[part], "{key}: {part}");
        }
        let text = native.stdout;
        assert!(
            text.contains("steps that more than half of the sourced companies use"),
            "{text}"
        );
        assert!(
            !text.contains("Team matching") && text.contains("Offer and negotiation"),
            "{text}"
        );
        return;
    }
    assert_eq!(result(&native), want, "{key}");
}

#[test]
fn saved_and_explicit_pm_text_report_the_rule_without_exporting_the_line() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "map-2088-restricted-pm",
        cli: &[],
        files: &[PLAIN, ZONE, ("day/pm-2026-10-30.md", PRIVATE_DRAFT)],
    });
    same(&home, &["day", "send"], "restricted saved draft");
    let home = prepare_setup(&Setup {
        id: "map-2088-explicit-pm",
        cli: &[],
        files: &[PLAIN, ZONE],
    });
    same(
        &home,
        &["day", "send", "--text", PRIVATE_DRAFT],
        "restricted explicit text",
    );
}

#[test]
fn the_unknown_company_keeps_shared_ai_guidance_and_blank_names_fail() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "map-2088-unknown-company",
        cli: &[],
        files: &[PLAIN, ZONE],
    });
    for (name, label) in [
        ("Synthetic Unseeded Company", "unknown company guide"),
        ("  ", "blank company name"),
    ] {
        same(&home, &["interview", name, "--show"], label);
    }
    same(
        &home,
        &["interview", "  ", "--level", "3", "--show", "--no-sources"],
        "blank company name with explicit display and level options",
    );
}

#[test]
fn review_uses_the_pinned_day_for_evidence_age_and_the_last_workday() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "map-2088-pinned-review",
        cli: &[],
        files: &[
            PLAIN,
            ZONE,
            (
                "work/evidence.jsonl",
                "{\"id\":\"note:synthetic\",\"kind\":\"note\",\"title\":\"Shipped a synthetic export\",\"at\":\"2026-10-30T12:00:00+00:00\",\"tags\":[\"delivery\"],\"origin\":\"user\"}\n",
            ),
            (
                "day/plan-2026-10-30.json",
                r#"{"day":"2026-10-30","schedule":[{"task":"t001"}]}"#,
            ),
        ],
    });
    same(&home, &["review"], "review of today's kept evidence");
}

/// #1995: with no readable machine zone, `review` uses UTC and names the
/// setting once.
#[test]
fn review_names_the_timezone_setting_once_with_no_machine_zone() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "review-no-machine-zone",
        cli: &[],
        files: &[PLAIN],
    });
    common::with_env(&mut home, "TZ", "Invalid/Zone");
    same(&home, &["review"], "review with no machine zone");
    common::restore(&home);
    let mut cmd = std::process::Command::new(common::BIN);
    common::base(&mut cmd, &home);
    let ran = cmd.arg("review").output().unwrap();
    let said = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(
        said.matches("cannot read this machine's time zone, so times use UTC; fix: careerbrew config set timezone")
            .count(),
        1,
        "{said}"
    );
    // A zone that reads gives no line.
    let mut cmd = std::process::Command::new(common::BIN);
    common::base(&mut cmd, &home);
    let ran = cmd.arg("review").env("TZ", "Etc/GMT+4").output().unwrap();
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(said.is_empty(), "{said}");
}

#[test]
fn the_machine_zone_can_change_after_a_single_warning() {
    if std::env::var_os("SYNTH_ZONE_CHILD").is_some() {
        use careerbrew_projects::zone::system_zone;
        assert_eq!(system_zone().name(), "UTC");
        assert_eq!(system_zone().name(), "UTC");
        std::env::set_var("TZ", "Etc/GMT+4");
        assert_eq!(system_zone().name(), "Etc/GMT+4");
        return;
    }
    let run = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            std::thread::current().name().unwrap(),
            "--nocapture",
        ])
        .env("SYNTH_ZONE_CHILD", "1")
        .env("TZ", "Invalid/Zone")
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    let err = String::from_utf8(run.stderr).unwrap();
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(
        err.contains("UTC") && err.contains("careerbrew config set timezone"),
        "{err}"
    );
}
