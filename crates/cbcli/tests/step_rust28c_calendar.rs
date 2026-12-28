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
const ZONE: (&str, &str) = (
    "settings.yaml",
    "run_pages: false\ntimezone: America/Toronto\nwork_days: [0, 1, 2, 3, 4, 5, 6]\n",
);
/// The DAY cases, in a named zone: the machine's own zone does not matter.
const UTC: (&str, &str) = ("settings.yaml", "run_pages: false\ntimezone: UTC\n");
const NO_DAYS: (&str, &str) = (
    "settings.yaml",
    "run_pages: false\ntimezone: UTC\nwork_days: []\n",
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
fn calendar(events: &[&str]) -> String {
    let mut out = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:synthetic\r\n");
    for (i, event) in events.iter().enumerate() {
        out.push_str("BEGIN:VEVENT\r\n");
        // An exception names its series.
        if !event.starts_with("UID:") {
            out.push_str(&format!("UID:synthetic-{i}\r\n"));
        }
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

/// A skipped date, and one instance moved to another time.
const EXDATE: &[&str] = &[
    "DTSTART:20261123T100000Z|DTEND:20261123T110000Z|RRULE:FREQ=WEEKLY;COUNT=4|EXDATE:20261130T100000Z|SUMMARY:Synthetic skipped",
    "DTSTART:20261130T130000Z|DTEND:20261130T140000Z|SUMMARY:Synthetic kept",
];
const MOVED: &[&str] = &[
    "UID:moved|DTSTART:20261123T100000Z|DTEND:20261123T110000Z|RRULE:FREQ=WEEKLY;COUNT=4|SUMMARY:Synthetic series",
    "UID:moved|RECURRENCE-ID:20261130T100000Z|DTSTART:20261130T140000Z|DTEND:20261130T150000Z|SUMMARY:Synthetic moved",
];
/// Calendars the port hands to Python.
const FLOATING: &[&str] =
    &["DTSTART:20261130T100000|DTEND:20261130T110000|SUMMARY:Synthetic floating"];
const UNKNOWN_ZONE: &[&str] = &[
    "DTSTART;TZID=Synthetic/Nowhere:20261130T100000|DTEND;TZID=Synthetic/Nowhere:20261130T110000|SUMMARY:Synthetic unknown",
];
const LOWER: &[&str] =
    &["dtstart:20261130T100000Z|dtend:20261130T110000Z|summary:x|rrule:FREQ=DAILY;COUNT=2"];
/// A weekly night shift. On 2027-03-14 it still ends at 06:00 on the clock.
const OVERNIGHT: &[&str] = &[
    "DTSTART;TZID=America/Toronto:20270227T220000|DTEND;TZID=America/Toronto:20270228T060000|RRULE:FREQ=WEEKLY;COUNT=5|SUMMARY:Synthetic night shift",
];

/// A title with every text escape a calendar export writes.
const ESCAPED: &[&str] = &[
    "DTSTART:20261130T100000Z|DTEND:20261130T110000Z|SUMMARY:Synthetic review\\, part one\\; path a\\\\b\\nsecond line",
    "DTSTART:20261130T130000Z|DTEND:20261130T140000Z|summary;LANGUAGE=en:Synthetic lower\\, comma",
];
/// Extra dates with their own lengths, and a rule Python does not read.
const PERIODS: &[&str] = &[
    "DTSTART:20261123T100000Z|DTEND:20261123T103000Z|RDATE;VALUE=PERIOD:20261130T100000Z/20261130T113000Z,20261130T140000Z/PT45M|SUMMARY:Synthetic periods",
];
const EXCLUDED_RULE: &[&str] = &[
    "DTSTART:20261129T120000Z|DTEND:20261129T123000Z|RRULE:FREQ=DAILY;COUNT=4|EXRULE:FREQ=DAILY;COUNT=2|SUMMARY:Synthetic exrule",
];
/// "This and future" edits: one moves later, one moves a day earlier.
const ONWARD: &[&str] = &[
    "UID:later|DTSTART:20261128T100000Z|DTEND:20261128T110000Z|RRULE:FREQ=DAILY;COUNT=6|SUMMARY:Synthetic daily",
    "UID:later|RECURRENCE-ID;RANGE=THISANDFUTURE:20261129T100000Z|DTSTART:20261129T140000Z|DTEND:20261129T143000Z|SUMMARY:Synthetic moved on",
    "UID:earlier|DTSTART:20261124T090000Z|DTEND:20261124T093000Z|RRULE:FREQ=WEEKLY;COUNT=4|SUMMARY:Synthetic weekly",
    "UID:earlier|RECURRENCE-ID;RANGE=THISANDFUTURE:20261124T090000Z|DTSTART:20261123T160000Z|DTEND:20261123T170000Z|SUMMARY:Synthetic day earlier",
];

const TWO_ZONES: &[&str] = &[
    "DTSTART;TZID=America/New_York:20261030T220000|DTEND:20261031T100000Z|RRULE:FREQ=DAILY|SUMMARY:Synthetic zones",
];
const DATE_EXDATE: &[&str] = &[
    "DTSTART:20261123T100000Z|DTEND:20261123T110000Z|RRULE:FREQ=WEEKLY;COUNT=4|EXDATE;VALUE=DATE:20261130|SUMMARY:Synthetic skipped day",
];
const REVERSED: &[&str] =
    &["DTSTART:20261130T110000Z|DTEND:20261130T100000Z|SUMMARY:Synthetic reversed"];
/// An `UNTIL` date on a timed series: the recurrence crate refuses it.
const UNTIL_DATE: &[&str] = &[
    "DTSTART:20261116T100000Z|DTEND:20261116T110000Z|RRULE:FREQ=WEEKLY;UNTIL=20261130|SUMMARY:Synthetic ending",
    "DTSTART:20261130T130000Z|DTEND:20261130T140000Z|SUMMARY:Synthetic kept",
];
/// More instances before today than the expansion returns. Python takes many
/// minutes to expand it, so only the native binary runs it.
const HOURLY: &[&str] = &[
    "DTSTART:20150101T000000Z|DTEND:20150101T001000Z|RRULE:FREQ=HOURLY|SUMMARY:Synthetic hourly",
];
/// Mondays only: the next workday is a week away.
const MONDAYS: (&str, &str) = (
    "settings.yaml",
    "run_pages: false\ntimezone: UTC\nwork_days: [0]\n",
);

/// The native binary alone hands over and saves no plan.
fn refuses_natively(home: &Home, args: &[&str]) {
    let seen = common::observe(home, args, &common::Side::Native);
    assert_eq!(seen.code, Some(64), "{args:?}: {}", seen.stdout);
    assert!(seen.stdout.is_empty() && seen.events.is_empty());
    assert!(!seen.files.iter().any(|f| f.starts_with("day/plan-")));
}

/// The command hands over to Python and leaves nothing behind.
fn refuses(
    id: &'static str,
    files: &'static [(&'static str, &'static str)],
    events: &[&str],
    args: &[&str],
) {
    let (seen, served) = compare_live(&home(id, files, events), args, false, id);
    // While recording, the answer is Python's own.
    if !oracle::recording() {
        assert!(!served, "{id} {args:?}");
        assert!(!seen.files.iter().any(|f| f.starts_with("day/plan-")));
    }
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
    const BASE: &[(&str, &str)] = &[PLAIN, UTC, TASKS, CALENDARS];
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
    // #815: after hours neither command builds a plan or suggests work.
    strict("2026-11-30T18:00:00");
    for args in FORMS {
        let home = home("calendar-evening", BASE, DAY);
        if args[1] == "plan" || oracle::recording() {
            assert_same(&home, args, true, "calendar-evening");
            continue;
        }
        let mut case = oracle::replay_case(&home, args, "calendar-evening");
        let want = &mut case["python"];
        want["stdout"] = if args[1] == "next" {
            "next: Work hours are over. Run `careerbrew day results` to review the day.\n".into()
        } else {
            want["stdout"]
                .as_str()
                .unwrap()
                .replacen("Right now: t003", "Right now: see the web app", 1)
                .into()
        };
        want["files"].as_array_mut().unwrap().retain(|v| {
            let path = v.as_str().unwrap();
            !path.starts_with("day/plan-")
                && !path.starts_with("day/suggestions.jsonl ")
                && !path.starts_with("day/.suggestions.jsonl.lock ")
        });
        let event = want["events"].as_array_mut().unwrap().remove(0);
        assert!(event.as_str().unwrap().contains("day.plan"));
        let got = common::observe(&home, args, &common::Side::Native);
        oracle::compare(&case, &got, true, "calendar-evening");
    }

    strict("2026-11-30T09:00:00");
    counts("calendar-day", BASE, DAY, 4);
    counts("calendar-midnight", BASE, MIDNIGHT, 2);
    counts("calendar-two", &[PLAIN, UTC, TASKS, TWO], DAY, 4);
    serve("calendar-midnight", BASE, MIDNIGHT);
    serve("calendar-missing", &[PLAIN, UTC, TASKS, MISSING], DAY);
    serve("calendar-two", &[PLAIN, UTC, TASKS, TWO], DAY);

    // A secret tool that cannot start gives a note, as in Python.
    for (id, files) in [
        ("calendar-link", &[PLAIN, UTC, TASKS, LINK]),
        ("calendar-reference", &[PLAIN, UTC, TASKS, REFERENCE]),
    ] {
        for args in FORMS {
            let mut home = home(id, files, DAY);
            // A Mac has a real `security` tool in /usr/bin. Hide it, so both
            // systems give one answer and no test asks the owner's Keychain.
            home.path = "/nonexistent".into();
            assert_same(&home, args, true, id);
        }
    }

    serve("calendar-exdate", BASE, EXDATE);
    serve("calendar-moved", BASE, MOVED);
    counts("calendar-exdate", BASE, EXDATE, 1);
    counts("calendar-moved", BASE, MOVED, 1);
    for (id, events) in [
        ("calendar-floating", FLOATING),
        ("calendar-lower-case", LOWER),
        ("calendar-escaped", ESCAPED),
        ("calendar-periods", PERIODS),
        ("calendar-exrule", EXCLUDED_RULE),
        ("calendar-onward", ONWARD),
    ] {
        for args in FORMS {
            assert_same(&home(id, BASE, events), args, true, id);
        }
    }
    counts("calendar-periods", BASE, PERIODS, 2);
    counts("calendar-onward", BASE, ONWARD, 2);
    // A file written by hand can spell its markers in any case.
    for args in FORMS {
        let marked = home("calendar-markers", BASE, DAY);
        // Each run restores the home from `snap`, so the text goes to both.
        let snap = marked.home.parent().unwrap().with_file_name("snap");
        for dir in [marked.home.clone(), snap.join("home")] {
            let file = dir.join("work.ics");
            let text = std::fs::read_to_string(&file)
                .unwrap()
                .replace("BEGIN:VEVENT", "Begin:vevent")
                .replace("END:VCALENDAR", "end:vcalendar");
            std::fs::write(&file, text).unwrap();
        }
        assert!(assert_same(&marked, args, true, "calendar-markers"));
    }
    for args in FORMS {
        // A zone name that means nothing is local time, as in Python.
        let unknown = home("calendar-unknown-zone", BASE, UNKNOWN_ZONE);
        assert!(compare_live(&unknown, args, true, "calendar-unknown-zone").1);
    }
    // No workday at all: `work focus` must refuse before it saves a plan.
    // Python looks for the next workday without end, so only the native
    // binary runs here.
    let none = home(
        "calendar-no-workdays",
        &[PLAIN, NO_DAYS, TASKS, CALENDARS],
        DAY,
    );
    let start = std::time::Instant::now();
    let seen = common::observe(&none, &["work", "focus"], &common::Side::Native);
    assert!(start.elapsed().as_secs() < 10);
    assert_eq!(seen.code, Some(1));
    assert!(seen.stdout.contains("work_days"));
    assert!(!seen.files.iter().any(|f| f.starts_with("day/plan-")));
    for args in FORMS {
        refuses_natively(&home("calendar-limit", BASE, HOURLY), args);
    }

    for (id, events) in [
        ("calendar-two-zones", TWO_ZONES),
        ("calendar-date-exdate", DATE_EXDATE),
        ("calendar-reversed", REVERSED),
        ("calendar-until-date", UNTIL_DATE),
    ] {
        for args in FORMS {
            refuses(id, BASE, events, args);
        }
    }
    // The next workday is 7 days away. A missing file counts each calendar read.
    const WEEKLY: &[(&str, &str)] = &[PLAIN, MONDAYS, TASKS, MISSING];
    assert!(assert_same(
        &home("calendar-week-ahead", WEEKLY, DAY),
        &["work", "focus"],
        true,
        "calendar-week-ahead"
    ));

    const EVERY_DAY: &[(&str, &str)] = &[PLAIN, ZONE, TASKS, CALENDARS];
    strict("2027-03-14T00:30:00");
    counts("calendar-clock-change", EVERY_DAY, CHANGE, 2);
    for now in ["2027-03-13T16:00:00", "2027-03-14T00:30:00"] {
        strict(now);
        serve("calendar-clock-change", EVERY_DAY, CHANGE);
    }
    for now in ["2027-03-14T05:00:00", "2027-03-14T06:30:00"] {
        strict(now);
        serve("calendar-overnight", EVERY_DAY, OVERNIGHT);
    }
}
