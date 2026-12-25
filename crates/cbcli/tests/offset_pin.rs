//! A pinned clock with the local zone's offset answers `day plan` like the
//! plain form, and any other offset stays with Python (#2111). Synthetic data.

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
        .env("CAREERBREW_HOME", &root)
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
fn any_other_offset_stays_with_python_and_writes_no_plan() {
    for (pin, date) in [
        // Not the zone's offset.
        ("2026-11-20T09:00:00+00:00", None),
        // The summer offset in winter.
        ("2026-11-20T09:00:00-04:00", None),
        // A day whose offset changes.
        ("2026-11-01T09:00:00-05:00", None),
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
