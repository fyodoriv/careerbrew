//! The first `day end` of a home against live Python. These cases print the
//! write time of a file that `day end` itself just made, from the file system
//! clock, so no recording can hold them (#2247).
mod common;

use common::*;

const NOW: &str = "2026-11-20T09:00:00+00:00";
const PAGES_OFF: &[(&str, &str)] = &[(".plaintext", ""), ("settings.yaml", "run_pages: false\n")];

/// Writes one data-root file into the live home and its snapshot, after
/// the setup commands (they print with `say`, so they need a profile that
/// Python can read).
fn plant(home: &Home, rel: &str, text: &str) {
    let live = home.home.parent().unwrap();
    for root in [live.to_path_buf(), live.with_file_name("snap")] {
        let path = root.join("data").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

#[test]
fn first_day_end_matches_python_with_a_calendar_and_evidence_sources() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "end-local-calendar-and-connectors",
        cli: &[],
        files: PAGES_OFF,
    });
    let calendar = home._dir.path().join("work.ics");
    std::fs::write(
        &calendar,
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:synthetic\r\nBEGIN:VEVENT\r\nUID:synthetic\r\nDTSTART:20261120T140000Z\r\nDTEND:20261120T150000Z\r\nSUMMARY:Synthetic review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    )
    .unwrap();
    home.fixture.push_str("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:synthetic\r\nBEGIN:VEVENT\r\nUID:synthetic\r\nDTSTART:20261120T140000Z\r\nDTEND:20261120T150000Z\r\nSUMMARY:Synthetic review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
    plant(
        &home,
        "day/calendars.yaml",
        &format!(
            "calendars:\n- kind: ics\n  path: '{}'\n",
            calendar.display()
        ),
    );
    plant(&home, "work/sources.yaml", "sources: [{kind: gh}]\n");
    plant(
        &home,
        "work/connectors.yaml",
        "connectors: [{kind: slack}]\n",
    );
    // A fixed wall clock also controls the day-log planner.
    with_env(&mut home, "TZ", "Etc/UTC");
    let (end, _) = compare_live(
        &home,
        &["day", "end", "--json"],
        true,
        "first end with calendar and sources",
    );
    assert_eq!(end.code, Some(0), "{end:?}");
}

#[test]
fn first_day_end_grades_the_selected_team_target_with_a_personal_override() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "end-team-target",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "run_pages: false\nselected_team: sample-team\n",
            ),
            (
                "plugins.lock.json",
                r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
            ),
            (
                "plugins/sample/careerbrew-plugin.yaml",
                "name: sample\nversion: '1'\nteam_settings: teams.yaml\n",
            ),
            (
                "plugins/sample/teams.yaml",
                "sample-team:\n  target_level: staff\n  feed_ask_overdue_hours: 5\n",
            ),
        ],
    });
    let args = ["day", "end", "--json"];
    let (staff, _) = compare_live(&home, &args, true, "team grading target");
    assert!(staff
        .events
        .iter()
        .any(|row| row.contains("work.ladder_grade")));
    plant(
        &home,
        "settings.yaml",
        "run_pages: false\nselected_team: sample-team\ntarget_level: synthetic-unknown\n",
    );
    let (unknown, _) = compare_live(&home, &args, true, "personal grading target");
    assert_eq!(unknown.code, Some(0));
    assert!(unknown
        .events
        .iter()
        .all(|row| !row.contains("work.ladder_grade")));
    plant(
        &home,
        "plugins/sample/teams.yaml",
        "sample-team:\n  feed_ask_overdue_hours: 5\n",
    );
    plant(
        &home,
        "settings.yaml",
        "run_pages: false\nselected_team: sample-team\n",
    );
    let (overdue, _) = compare_live(&home, &args, true, "team ask aging does not change day end");
    assert_eq!(overdue.code, Some(0));
}

#[test]
fn first_day_end_grades_against_the_plugin_ladder() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "end-plugin-ladder",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "run_pages: false\nselected_team: sample-team\n"),
            (
                "plugins.lock.json",
                r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
            ),
            (
                "plugins/sample/careerbrew-plugin.yaml",
                "name: sample\nversion: '1'\nteam_settings: teams.yaml\nprovides:\n  ladders: ladders/*.yaml\n",
            ),
            (
                "plugins/sample/teams.yaml",
                "sample-team:\n  ladder: sample-eng\n  target_level: one\n",
            ),
            (
                "plugins/sample/ladders/engineering.yaml",
                "id: sample-eng\nlevels: [one]\ncompetencies:\n- {id: review, name: Review, weight: 1, signals: {}, expect: {one: 1}}\n",
            ),
        ],
    });
    let (end, _) = compare_live(
        &home,
        &["day", "end", "--json"],
        true,
        "first end grades against the selected plugin ladder",
    );
    assert_eq!(end.code, Some(0));
    assert!(end
        .events
        .iter()
        .any(|row| row.contains("work.ladder_grade") && row.contains("none\": 1")));
}

#[test]
fn first_day_end_matches_python_with_a_recorded_outlook_calendar() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "end-outlook-calendar",
        cli: &[],
        files: PAGES_OFF,
    });
    let fixtures = home._dir.path().join("outlook-http");
    let graph = fixtures.join("graph.microsoft.com");
    std::fs::create_dir_all(&graph).unwrap();
    std::fs::write(
        graph.join("v1.0_me_calendarView.json"),
        r#"{"value":[{"id":"synthetic-meeting","subject":"Synthetic review","start":{"dateTime":"2026-11-20T14:30:00.0000000"},"end":{"dateTime":"2026-11-20T15:00:00.0000000"},"showAs":"busy"}]}"#,
    )
    .unwrap();
    home.fixture.push_str(r#"{"value":[{"id":"synthetic-meeting","subject":"Synthetic review","start":{"dateTime":"2026-11-20T14:30:00.0000000"},"end":{"dateTime":"2026-11-20T15:00:00.0000000"},"showAs":"busy"}]}"#);
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    with_env(&mut home, "SYNTHETIC_OUTLOOK", "synthetic");
    let args = ["day", "end", "--json"];
    plant(
        &home,
        "work/connectors.yaml",
        "connectors:\n- {kind: outlook, token: 'env:SYNTHETIC_OUTLOOK'}\n",
    );
    let (end, _) = compare_live(
        &home,
        &args,
        true,
        "first end reads Outlook calendar events",
    );
    assert_eq!(end.code, Some(0));
    let login = fixtures.join("login.microsoftonline.com");
    std::fs::create_dir_all(&login).unwrap();
    std::fs::write(
        login.join("organizations_oauth2_v2.0_token.json"),
        r#"{"access_token":"synthetic-access","expires_in":3600}"#,
    )
    .unwrap();
    plant(&home, "work/outlook-auth.json", "{\"reconnect\": true}");
    plant(
        &home,
        "work/connectors.yaml",
        "connectors:\n- {kind: outlook, auth: device, client_id: synthetic, token: 'env:SYNTHETIC_OUTLOOK'}\n",
    );
    let (device, _) = compare_live(&home, &args, true, "first end refreshes Outlook sign-in");
    assert_eq!(device.code, Some(0));
    std::fs::write(
        graph.join("v1.0_me_calendarView.json"),
        r#"{"__status":503}"#,
    )
    .unwrap();
    let (failed_calendar, _) = compare_live(
        &home,
        &args,
        true,
        "day end saves after a Graph outage following refresh",
    );
    assert_eq!(failed_calendar.code, Some(0));
    assert!(failed_calendar
        .events
        .iter()
        .any(|row| row.contains("calendar.error")
            && row.contains("httperror")
            && row.contains("graph")));
    assert!(failed_calendar
        .files
        .iter()
        .any(|file| file.starts_with("day/work-2026-11-20.json ")));
    assert!(failed_calendar
        .files
        .iter()
        .any(|file| file.starts_with("work/outlook-auth.json ")));

    std::fs::write(graph.join("v1.0_me_calendarView.json"), r#"{"value":[]}"#).unwrap();
    plant(&home, "work/connectors.yaml", "connectors: []\n");
    plant(
        &home,
        "plugins.lock.json",
        r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
    );
    plant(
        &home,
        "plugins/sample/careerbrew-plugin.yaml",
        "name: sample\nversion: '1'\nprovides: {evidence_sources: sources.yaml}\n",
    );
    plant(
        &home,
        "plugins/sample/sources.yaml",
        "sources: [{kind: outlook, token: 'env:SYNTHETIC_OUTLOOK'}]\n",
    );
    let (plugin, _) = compare_live(
        &home,
        &args,
        true,
        "first end reads a plugin Outlook calendar",
    );
    assert_eq!(plugin.code, Some(0));
}
