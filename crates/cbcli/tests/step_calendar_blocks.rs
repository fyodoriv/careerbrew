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
        (
            "month-day",
            format!("{fixed}RRULE:FREQ=YEARLY;BYMONTH=3;BYMONTHDAY=1\n"),
        ),
    ] {
        replay(label, &[calendar("local", zone, &part, 12)]);
    }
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
