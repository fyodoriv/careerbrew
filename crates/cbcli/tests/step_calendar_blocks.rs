//! Local zone definitions and their lifetime across calendar files (#2371).
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

fn calendar(id: &str, zone: &str, part: &str, hour: u8) -> String {
    let block = if part.is_empty() {
        String::new()
    } else {
        format!("BEGIN:VTIMEZONE\nTZID:{zone}\nBEGIN:STANDARD\n{part}END:STANDARD\nEND:VTIMEZONE\n")
    };
    let end = hour + 1;
    format!("BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:synthetic\n{block}BEGIN:VEVENT\nUID:{id}\nDTSTART;TZID={zone}:20261130T{hour:02}0000\nDTEND;TZID={zone}:20261130T{end:02}0000\nSUMMARY:Review {id}\nEND:VEVENT\nEND:VCALENDAR\n").replace('\n', "\r\n")
}

fn replay(label: &'static str, sources: &[String]) {
    let mut config = String::from("calendars:\n");
    for i in 0..sources.len() {
        config.push_str(&format!("- {{kind: ics, path: '~/sample{i}.ics'}}\n"));
    }
    let home = oracle::prepare_setup(&common::Setup {
        id: label,
        cli: &[],
        files: vec![
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ("day/calendars.yaml", config.leak()),
            (
                "work/tasks.yaml",
                "tasks: [{id: t1, title: Alpha task, status: todo, estimate_h: 1}]\n",
            ),
        ]
        .leak(),
    });
    let snap = home.home.parent().unwrap().with_file_name("snap");
    for (i, source) in sources.iter().enumerate() {
        for dir in [home.home.clone(), snap.join("home")] {
            std::fs::write(dir.join(format!("sample{i}.ics")), source).unwrap();
        }
    }
    for args in [["day", "plan"], ["day", "next"], ["work", "focus"]] {
        oracle::compare_live(&home, &args, true, label);
    }
}

#[test]
fn local_zone_blocks_match_python() {
    common::strict("2026-11-30T10:00:00");
    let zone = "Eastern Standard Time";
    let fixed = "DTSTART:20000101T000000\nTZOFFSETFROM:+0100\nTZOFFSETTO:+0100\n";
    for (label, part) in [
        (
            "unknown-rule",
            format!("{fixed}RRULE:FREQ=YEARLY;UNKNOWN=1\n"),
        ),
        ("missing-to", fixed.replace("TZOFFSETTO:+0100\n", "")),
        (
            "missing-start",
            fixed.replace("DTSTART:20000101T000000\n", ""),
        ),
    ] {
        replay(label, &[calendar("local", zone, &part, 12)]);
    }
    mixed_clocks();
    transitions();
    for (label, name) in [
        ("shared-windows", zone),
        ("shared-custom", "Synthetic/Review"),
    ] {
        replay(
            label,
            &[
                calendar("early", name, fixed, 11),
                calendar("middle", name, &fixed.replace("+0100", "+0300"), 14),
                calendar("late", name, "", 17),
            ],
        );
    }
}

fn mixed_clocks() {
    let fixed = "DTSTART:20000101T000000\nTZOFFSETFROM:+0200\nTZOFFSETTO:+0200\n";
    let file = calendar("mixed", "Synthetic/Local", fixed, 10);
    replay(
        "utc-end",
        &[file.replace(
            "DTEND;TZID=Synthetic/Local:20261130T110000",
            "DTEND:20261130T090000Z",
        )],
    );
    let floating = "BEGIN:VEVENT\r\nUID:floating\r\nDTSTART:20261130T120000\r\nDTEND:20261130T130000\r\nSUMMARY:Floating\r\nEND:VEVENT\r\n";
    replay(
        "floating",
        &[file.replace("END:VCALENDAR", &format!("{floating}END:VCALENDAR"))],
    );
    let series = file.replace("20261130", "20261129").replace(
        "SUMMARY:",
        "RRULE:FREQ=DAILY\r\nEXDATE:20261130T080000Z\r\nSUMMARY:",
    );
    replay("utc-exclusion", &[series]);
}

fn transitions() {
    let standard = "DTSTART:20240201T020000\nTZOFFSETFROM:-0400\nTZOFFSETTO:-0500\nRRULE:FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=1\n";
    let daylight =
        "BEGIN:DAYLIGHT\r\nDTSTART:20241130T020000\r\nTZOFFSETFROM:-0500\r\nTZOFFSETTO:-0400\r\n";
    let file = |changes: &str| {
        calendar("change", "Synthetic/Shift", standard, 11).replace(
            "END:VTIMEZONE",
            &format!("{daylight}{changes}END:DAYLIGHT\r\nEND:VTIMEZONE"),
        )
    };
    let yearly = "RRULE:FREQ=YEARLY;BYMONTH=11;BYMONTHDAY=30\r\n";
    replay("month-day", &[file(yearly)]);
    replay(
        "exrule",
        &[file(&format!(
            "{yearly}EXRULE:FREQ=YEARLY;INTERVAL=2;BYMONTH=11;BYMONTHDAY=30\r\n"
        ))],
    );
    let dates = "RDATE:20251130T020000,20261130T020000\r\n";
    replay("transition-rdate", &[file(dates)]);
    replay(
        "transition-exdate",
        &[file(&format!("{dates}EXDATE:20261130T020000\r\n"))],
    );

    // 04:00 UTC is still 23:00 on the previous day. The 23:30
    // occurrence is past UNTIL even though the clocks change later.
    let late = file(yearly)
        .replace("20261130T110000", "20261128T233000")
        .replace("20261130T120000", "20261129T003000")
        .replace(
            "SUMMARY:",
            "RRULE:FREQ=DAILY;UNTIL=20261130T040000Z\r\nSUMMARY:",
        );
    replay("before-transition-until", &[late]);
}

#[test]
fn the_day_starts_before_the_local_spring_transition() {
    use careerbrew_sources::calendar::{parse_ics, zone};
    use chrono::NaiveDate;
    let source = "BEGIN:VCALENDAR\r\nBEGIN:VTIMEZONE\r\nTZID:Local/Shift\r\n\
        BEGIN:STANDARD\r\nDTSTART:20251102T020000\r\nTZOFFSETFROM:-0400\r\nTZOFFSETTO:-0500\r\nEND:STANDARD\r\n\
        BEGIN:DAYLIGHT\r\nDTSTART:20260308T020000\r\nTZOFFSETFROM:-0500\r\nTZOFFSETTO:-0400\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\n\
        BEGIN:VEVENT\r\nUID:night\r\nDTSTART;TZID=Local/Shift:20260307T233000\r\nDTEND;TZID=Local/Shift:20260307T234500\r\nRRULE:FREQ=DAILY;COUNT=2\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    // Midnight at UTC-04 is 23:00 in the custom zone until 07:00 UTC.
    let day = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap();
    let events = parse_ics(source, day, zone("Etc/GMT+4").unwrap(), &[]).unwrap();
    assert_eq!(events[0].start.format("%H:%M").to_string(), "00:30");
    assert_eq!(events[0].end.format("%H:%M").to_string(), "00:45");
}
