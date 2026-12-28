//! A pinned clock with an offset answers `day plan` like the plain form of the
//! same instant, as long as both name the same day (#2111, #2246). Any other
//! offset stays with Python. Synthetic data.

use std::{fs, path::Path, process::Command};

const TASKS: &str =
    "tasks:\n- id: t001\n  title: Ship the export\n  impact: 4\n  urgency: 3\n  estimate_h: 2\n";

/// The exit code, the printed text and the saved plan of one `day plan` run.
fn plan(zone: &str, pin: &str, date: Option<&str>) -> (Option<i32>, String, Option<String>) {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let root = home.join("data");
    fs::create_dir_all(root.join("work")).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    let settings = format!("timezone: {zone}\nrun_pages: false\n");
    fs::write(root.join("settings.yaml"), settings).unwrap();
    fs::write(root.join("work/tasks.yaml"), TASKS).unwrap();
    let mut args = vec!["day", "plan"];
    args.extend(date.into_iter().flat_map(|date| ["--date", date]));
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(&args)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&root),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_NOW", pin)
        .env("DO_NOT_TRACK", "1")
        .output()
        .unwrap();
    let day = date.unwrap_or(&pin[..10]);
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        fs::read_to_string(root.join(format!("day/plan-{day}.json"))).ok(),
    )
}

#[test]
fn an_offset_of_the_local_zone_answers_like_the_plain_pin() {
    for (zone, day, offset, date) in [
        ("Etc/UTC", "2026-11-20", "+00:00", None),
        ("Etc/UTC", "2026-11-20", "Z", None),
        ("America/New_York", "2026-11-20", "-05:00", None),
        (
            "America/New_York",
            "2026-11-20",
            "-05:00",
            Some("2026-11-23"),
        ),
        ("Asia/Kolkata", "2026-11-20", "+05:30", None),
    ] {
        let plain = plan(zone, &format!("{day}T09:00:00"), date);
        assert_eq!(plain.0, Some(0), "{zone}: {plain:?}");
        assert!(plain.1.contains("t001"), "{plain:?}");
        assert!(plain.2.is_some(), "{plain:?}");
        let aware = plan(zone, &format!("{day}T09:00:00{offset}"), date);
        assert_eq!(aware, plain, "{zone} {offset} {date:?}");
    }
}

#[test]
fn another_offset_on_the_same_day_plans_from_the_same_instant() {
    let plain = plan("America/New_York", "2026-11-20T10:00:00", None);
    assert_eq!(plain.0, Some(0), "{plain:?}");
    assert!(plain.1.contains("10:00-12:00  t001"), "{plain:?}");
    // Not the zone's offset, and the summer offset in winter.
    for pin in ["2026-11-20T15:00:00+00:00", "2026-11-20T11:00:00-04:00"] {
        assert_eq!(plan("America/New_York", pin, None), plain, "{pin}");
    }
}

/// Before #3059 this day stayed with Python: the offset changes during it.
#[test]
fn the_local_offset_answers_on_a_clock_change_day() {
    let plain = plan("America/New_York", "2026-11-01T09:00:00", None);
    assert_eq!(plain.0, Some(0), "{plain:?}");
    let aware = plan("America/New_York", "2026-11-01T09:00:00-05:00", None);
    assert_eq!(aware, plain);
}

#[test]
fn an_offset_that_names_another_day_stays_with_python_and_writes_no_plan() {
    for (pin, date) in [
        // Still the day before in the local zone.
        ("2026-11-20T03:00:00+00:00", None),
        // A requested day on the other side of a clock change.
        ("2026-11-20T09:00:00-05:00", Some("2026-10-20")),
    ] {
        let got = plan("America/New_York", pin, date);
        assert_eq!(
            (got.0, got.2),
            (Some(64), None),
            "{pin} {date:?}: {}",
            got.1
        );
    }
}
