//! Local calendar files in the planner (#1256), through `day plan`,
//! `day next` and `work focus`. The `.ics` files sit in the synthetic home,
//! outside the data root. All cases live in one test: `strict` sets the clock
//! for the whole test binary.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::{strict, Home, Setup};
use oracle::{assert_same, compare_live, prepare_setup};

const FORMS: &[&[&str]] = &[&["day", "plan"], &["day", "next"], &["work", "focus"]];

const PLAIN: (&str, &str) = (".plaintext", "");
const SETTINGS: (&str, &str) = ("settings.yaml", "run_pages: false\n");
const ZONE: (&str, &str) = (
    "settings.yaml",
    "run_pages: false\ntimezone: America/Toronto\nwork_days: [0, 1, 2, 3, 4, 5, 6]\n",
);
const TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: 5
  estimate_h: 2
  due: '2026-12-02'
- id: t002
  title: Write a design doc for the synthetic cache
  impact: 4
  estimate_h: 1
- id: t003
  title: Review the synthetic change
  estimate_h: 0.5
- id: t004
  title: Migrate the synthetic queue
  estimate_h: 4
",
);
const CALENDARS: (&str, &str) = (
    "day/calendars.yaml",
    "calendars:\n- {kind: ics, path: ~/work.ics, me: [me@example.com]}\n",
);
const TWO: (&str, &str) = (
    "day/calendars.yaml",
    "calendars:\n- {kind: ics, path: ~/work.ics}\n- {kind: ics, path: ~/gone.ics}\n",
);
const MISSING: (&str, &str) = (
    "day/calendars.yaml",
    "calendars:\n- {kind: ics, path: ~/gone.ics}\n",
);
const LINK: (&str, &str) = (
    "day/calendars.yaml",
    "calendars:\n- {kind: ics, url: 'keychain:careerbrew.ics.synthetic'}\n",
);
const REFERENCE: (&str, &str) = (
    "day/calendars.yaml",
    "calendars:\n- {kind: ics, url: 'op://synthetic/calendar/url'}\n",
);
const GRAPH: (&str, &str) = (
    "day/calendars.yaml",
    "calendars:\n- {kind: graph, token: 'keychain:careerbrew.graph.synthetic'}\n",
);

fn calendar(events: &[&str]) -> String {
    let mut out = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:synthetic\r\n");
    for (i, event) in events.iter().enumerate() {
        out.push_str(&format!("BEGIN:VEVENT\r\nUID:synthetic-{i}\r\n"));
        for line in event.split('|') {
            out.push_str(line);
            out.push_str("\r\n");
        }
        out.push_str("END:VEVENT\r\n");
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

/// Meetings, a tie, a busy series, and the two kinds that are not busy.
const DAY: &[&str] = &[
    "DTSTART:20261130T100000Z|DTEND:20261130T110000Z|SUMMARY:Synthetic review",
    "DTSTART:20261130T130000Z|DTEND:20261130T133000Z|SUMMARY:Synthetic one to one",
    "DTSTART:20261123T130000Z|DTEND:20261123T140000Z|RRULE:FREQ=WEEKLY;COUNT=4|SUMMARY:Synthetic sync",
    "DTSTART;VALUE=DATE:20261130|DTEND;VALUE=DATE:20261201|SUMMARY:Synthetic holiday",
    "DTSTART:20261130T150000Z|DTEND:20261130T160000Z|TRANSP:TRANSPARENT|SUMMARY:Synthetic hold",
    "DTSTART:20261201T090000Z|DTEND:20261201T100000Z|SUMMARY:Synthetic planning",
    "DTSTART:20261130T190000Z|DTEND:20261130T193000Z|CLASS:PRIVATE|SUMMARY:Synthetic evening",
];
/// One event ends this morning, and one starts tonight and ends tomorrow.
const MIDNIGHT: &[&str] = &[
    "DTSTART:20261129T230000Z|DTEND:20261130T100000Z|SUMMARY:Synthetic night",
    "DTSTART:20261130T160000Z|DTEND:20261201T010000Z|SUMMARY:Synthetic deploy",
];
/// The clocks go forward at 02:00 on 2027-03-14 in Toronto.
const CHANGE: &[&str] = &[
    "DTSTART;TZID=America/Toronto:20270312T100000|DTEND;TZID=America/Toronto:20270312T110000|RRULE:FREQ=DAILY;COUNT=5|SUMMARY:Synthetic standup",
    "DTSTART:20270314T060000Z|DTEND:20270314T143000Z|SUMMARY:Synthetic migration",
];

fn home(id: &'static str, files: &'static [(&'static str, &'static str)], events: &[&str]) -> Home {
    let home = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    // Each run restores the home from `snap`, so the file goes to both.
    for dir in [
        home.home.clone(),
        home.home
            .parent()
            .unwrap()
            .with_file_name("snap")
            .join("home"),
    ] {
        std::fs::write(dir.join("work.ics"), calendar(events)).unwrap();
    }
    home
}

/// Every command from its own copy of the home.
fn serve(id: &'static str, files: &'static [(&'static str, &'static str)], events: &[&str]) {
    for args in FORMS {
        assert!(assert_same(&home(id, files, events), args, true, id));
    }
    keep(id, files, events);
}

/// `day plan` must count `meetings`: an unread file would still match Python.
fn counts(
    id: &'static str,
    files: &'static [(&'static str, &'static str)],
    events: &[&str],
    meetings: usize,
) {
    let (seen, _) = compare_live(&home(id, files, events), FORMS[0], true, id);
    assert!(
        seen.stdout.contains(&format!(": {meetings} meeting(s),")),
        "{id}: {}",
        seen.stdout
    );
}

fn keep(id: &'static str, files: &'static [(&'static str, &'static str)], events: &[&str]) {
    // A second command reads the plan the first one saved.
    let kept = home(id, files, events);
    for args in [&["day", "plan"], &["day", "next"]] {
        assert!(assert_same(&kept, args, true, id));
    }
}

#[test]
fn local_calendar_files_match_python() {
    const BASE: &[(&str, &str)] = &[PLAIN, SETTINGS, TASKS, CALENDARS];
    // Before work, free before a meeting, just before it and inside it.
    for now in [
        "2026-11-30T08:00:00",
        "2026-11-30T09:00:00",
        "2026-11-30T09:55:00",
        "2026-11-30T10:30:00",
    ] {
        strict(now);
        serve("calendar-day", BASE, DAY);
    }
    // After work with a meeting still to come, the window runs to it. No
    // task is planned then, so `day next` still hands over to Python.
    strict("2026-11-30T18:00:00");
    for args in FORMS {
        let served = assert_same(
            &home("calendar-evening", BASE, DAY),
            args,
            false,
            "calendar-evening",
        );
        assert_eq!(served, args[1] != "next", "{args:?}");
    }

    strict("2026-11-30T09:00:00");
    counts("calendar-day", BASE, DAY, 4);
    counts("calendar-midnight", BASE, MIDNIGHT, 2);
    counts("calendar-two", &[PLAIN, SETTINGS, TASKS, TWO], DAY, 4);
    serve("calendar-midnight", BASE, MIDNIGHT);
    serve("calendar-missing", &[PLAIN, SETTINGS, TASKS, MISSING], DAY);
    serve("calendar-two", &[PLAIN, SETTINGS, TASKS, TWO], DAY);

    // A remote calendar and a secret reference refuse before any write.
    for (id, files) in [
        ("calendar-link", &[PLAIN, SETTINGS, TASKS, LINK]),
        ("calendar-reference", &[PLAIN, SETTINGS, TASKS, REFERENCE]),
        ("calendar-graph", &[PLAIN, SETTINGS, TASKS, GRAPH]),
    ] {
        for args in FORMS {
            let home = home(id, files, DAY);
            let (seen, served) = compare_live(&home, args, false, id);
            // While recording, the answer is Python's own.
            if !oracle::recording() {
                assert!(!served, "{id} {args:?}");
                assert!(!seen.files.iter().any(|f| f.starts_with("day/plan-")));
            }
        }
    }

    const EVERY_DAY: &[(&str, &str)] = &[PLAIN, ZONE, TASKS, CALENDARS];
    strict("2027-03-14T00:30:00");
    counts("calendar-clock-change", EVERY_DAY, CHANGE, 2);
    for now in ["2027-03-13T16:00:00", "2027-03-14T00:30:00"] {
        strict(now);
        serve("calendar-clock-change", EVERY_DAY, CHANGE);
    }
}
