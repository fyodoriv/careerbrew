//! Intentional differences from Python (#815–819). Keep its answers frozen.
use super::{Home, Value};

fn home() -> Home {
    let h = Home::new();
    h.write("settings.yaml", "run_pages: false\ntimezone: UTC\n");
    h.write("work/tasks.yaml", "tasks:\n- {id: t001, title: Write a design doc, estimate_h: 1.5}\n- {id: t002, title: B, estimate_h: 2}\n");
    h
}

fn run(h: &Home, now: &str, args: &[&str]) -> String {
    let out = h
        .command(args)
        .env("CAREERBREW_NOW", now)
        .env("TZ", "UTC")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(h.python_starts().is_empty());
    String::from_utf8(out.stdout).unwrap()
}

fn calendar(h: &Home, event: &str) {
    h.write(
        "day/calendars.yaml",
        "calendars:\n- {kind: ics, path: ~/work.ics}\n",
    );
    std::fs::write(h.dir.path().join("work.ics"),format!("BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:a\nSUMMARY:Away\n{event}\nEND:VEVENT\nEND:VCALENDAR\n")).unwrap();
}

fn monday(h: &Home) -> Value {
    run(h, "2026-11-30T09:00:00", &["day", "plan"]);
    serde_json::from_slice(&std::fs::read(h.data().join("day/plan-2026-11-30.json")).unwrap())
        .unwrap()
}

#[test]
fn evening_meeting_does_not_extend_work() {
    let h = home();
    calendar(&h, "DTSTART:20261130T190000Z\nDTEND:20261130T200000Z");
    let next = |now| run(&h, now, &["day", "next"]);
    let line = next("2026-11-30T17:00:00");
    assert!(line.contains("30 min free and nothing fits"), "{line}");
    for now in [
        "2026-11-30T17:30:00",
        "2026-11-30T18:00:00",
        "2026-11-30T18:55:00",
    ] {
        assert!(next(now).contains("Work hours are over"));
    }
}

#[test]
fn untagged_task_names_its_scored_gap() {
    let h = home();
    assert!(monday(&h)["schedule"][0]["reason"]
        .as_str()
        .unwrap()
        .contains("closes promotion gap design"));
    h.write("day/plan-2026-11-30.json", r#"{"schedule":[]}"#);
    let line = run(&h, "2026-11-30T10:00:00", &["day", "next"]);
    assert!(line.contains("closes promotion gap design"), "{line}");
}

#[test]
fn unrelated_replay_keeps_named_gaps_for_the_same_title() {
    let text = r#"{"schedule":[{"title":"Synthetic refactor","reason":"closes promotion gap quality; impact 3"}]}"#;
    assert_eq!(
        super::common::before_816("day/plan-2026-11-30.json", text),
        text
    );
}

#[test]
fn latest_work_plan_within_seven_days_wins() {
    for (date, carry) in [("27", true), ("23", true), ("20", false)] {
        let h = home();
        h.write(
            &format!("day/plan-2026-11-{date}.json"),
            r#"{"schedule":[{"task":"t002"}]}"#,
        );
        h.write("day/plan-2026-11-29.json", r#"{"schedule":[]}"#);
        let plan = monday(&h);
        assert_eq!(plan["schedule"][0]["carry_over"], carry);
        if carry {
            assert_eq!(plan["schedule"][0]["task"], "t002");
        }
    }
}

#[test]
fn damaged_older_plan_does_not_hide_the_last_valid_plan() {
    let h = home();
    h.write("day/plan-2026-11-27.json", "{");
    h.write(
        "day/plan-2026-11-26.json",
        r#"{"schedule":[{"task":"t002"}]}"#,
    );
    let plan = monday(&h);
    assert_eq!(plan["schedule"][0]["task"], "t002");
    assert_eq!(plan["schedule"][0]["carry_over"], true);
}

#[test]
fn a_day_out_of_office_says_why_and_suggests_nothing() {
    let day = "DTSTART;VALUE=DATE:20261130\nDTEND;VALUE=DATE:20261201\nTRANSP:OPAQUE";
    let h = home();
    calendar(&h, &format!("{day}\nX-MICROSOFT-CDO-BUSYSTATUS:OOF"));
    let planned = run(&h, "2026-11-30T09:00:00", &["day", "plan"]);
    assert!(planned.contains("You are out all day"), "{planned}");
    let next = run(&h, "2026-11-30T09:00:00", &["day", "next"]);
    assert!(next.starts_with("next: You are out all day"), "{next}");
    let plan = monday(&h);
    assert_eq!(plan["free_minutes"], 0);
    assert!(plan["schedule"].as_array().unwrap().is_empty());
}

/// A birthday, a holiday calendar and a reminder keep the day free.
#[test]
fn birthdays_holidays_and_reminders_stay_free() {
    for mark in [
        "TRANSP:TRANSPARENT\nCATEGORIES:BIRTHDAY",
        "TRANSP:OPAQUE\nX-MICROSOFT-CDO-BUSYSTATUS:FREE\nCATEGORIES:HOLIDAY",
        "DESCRIPTION:Reminder",
    ] {
        let h = home();
        calendar(
            &h,
            &format!("DTSTART;VALUE=DATE:20261130\nDTEND;VALUE=DATE:20261201\n{mark}"),
        );
        let plan = monday(&h);
        assert_eq!(plan["free_minutes"], 510, "{mark}");
        assert!(!plan["schedule"].as_array().unwrap().is_empty(), "{mark}");
    }
}

#[test]
fn only_busy_dates_block_the_day() {
    for (status, blocked) in [
        ("TRANSP:OPAQUE", true),
        ("TRANSP:TRANSPARENT", false),
        ("DESCRIPTION:Birthday", false),
    ] {
        let h = home();
        calendar(
            &h,
            &format!("DTSTART;VALUE=DATE:20261130\nDTEND;VALUE=DATE:20261201\n{status}"),
        );
        let plan = monday(&h);
        assert_eq!(plan["free_minutes"] == 0, blocked);
        assert_eq!(plan["schedule"].as_array().unwrap().is_empty(), blocked);
    }
}

#[test]
fn a_weekday_off_collects_with_tasks_but_never_plans_or_suggests() {
    for days in ["[0,1,2,3]", "[]"] {
        let h = home();
        h.write(
            "settings.yaml",
            &format!("run_pages: false\nwork_days: {days}\n"),
        );
        run(&h, "2026-11-27T10:00:00", &["__day-watch", "--turns=1"]);
        assert_eq!(h.cycles(), 1);
        assert!(!h.state()["last_plan_day"].is_string());
        assert!(!h.data().join("day/plan-2026-11-27.json").exists());
        assert!(h.state()["last_suggestion"].is_null());
        assert!(!h.data().join("day/suggestions.jsonl").exists());
    }
}

#[test]
fn start_without_a_workday_names_the_setting_before_writing() {
    for args in [
        &["start", "--no-web", "--no-watch"][..],
        &["start", "--no-web", "--no-watch", "--no-refresh"],
    ] {
        let h = home();
        h.write("settings.yaml", "run_pages: false\nwork_days: []\n");
        let before = super::common::data_tree(&h.data());
        // Observe the native refusal directly. The watcher's fallback
        // stub would replace the process and write its own cycle state.
        let out = h
            .command(args)
            .env("CAREERBREW_NATIVE_PYTHON", "none")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        assert!(String::from_utf8_lossy(&out.stderr)
            .contains("No workdays are set. Add at least one day to work_days"));
        assert_eq!(super::common::data_tree(&h.data()), before);

        // The same home must start natively once it has workdays.
        h.write("settings.yaml", "run_pages: false\nwork_days: [3,4]\n");
        let started = h
            .command(args)
            .env("CAREERBREW_NATIVE_PYTHON", "none")
            .output()
            .unwrap();
        assert!(started.status.success(), "{args:?}: {started:?}");
        assert!(String::from_utf8_lossy(&started.stdout).contains("planned for 2026-12-04"));
    }
}

#[test]
fn explicit_interval_does_not_consume_watch_weekends() {
    let h = Home::new();
    h.write("settings.yaml", "run_pages: false\nwatch_weekends: 1\n");
    run(
        &h,
        "2026-11-27T10:00:00",
        &["__day-watch", "--turns=1", "--interval=1"],
    );
    assert_eq!(h.cycles(), 1);
}

#[test]
fn watcher_uses_the_planners_week() {
    let schedule = careerbrew_day::planner::Inputs {
        days: [true, true, true, true, false, false, true],
        ..Default::default()
    };
    for (date, on) in [(29, true), (27, false)] {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 11, date)
            .unwrap()
            .and_hms_opt(10, 0, 0)
            .unwrap();
        assert_eq!(
            super::in_work_hours(now, "09:00", "17:30", false, &schedule),
            Some(true)
        );
        let h = Home::new();
        h.write(
            "settings.yaml",
            "run_pages: false\nwork_days: [6,0,1,2,3]\nwatch_weekends: true\n",
        );
        run(
            &h,
            &format!("2026-11-{date}T10:00:00"),
            &["__day-watch", "--turns=1", "--interval=1"],
        );
        assert_eq!(h.cycles(), 1);
        assert_eq!(h.state()["last_plan_day"].is_string(), on);
        assert_eq!(
            h.data()
                .join(format!("day/plan-2026-11-{date}.json"))
                .exists(),
            on
        );
    }
}
