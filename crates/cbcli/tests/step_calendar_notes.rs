//! A calendar that gives a note and no meetings (#2371, #1995): a subscribed
//! link that answers with something else than a calendar, and a local file
//! that cannot be read as one. Also a Windows time zone name, which gives
//! meetings.
mod common;
// A start needs the masked comparison of the refresh: its clock and usage.
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;

use common::{native_checkout, observe, strict, with_env, Home, Setup, Side};
use oracle::{compare_live, prepare_setup, recording};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

const NOW: &str = "2026-11-30T10:00:00";

const EVENT: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:synthetic\r\nBEGIN:VEVENT\r\nUID:one\r\nDTSTART:20261130T130000Z\r\nDTEND:20261130T140000Z\r\nSUMMARY:Synthetic review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

/// `EVENT` from 08:30 to 09:30 in the zone a file calls `zone`.
fn zoned(zone: &str) -> String {
    EVENT
        .replace(
            "DTSTART:20261130T130000Z",
            &format!("DTSTART;TZID={zone}:20261130T083000"),
        )
        .replace(
            "DTEND:20261130T140000Z",
            &format!("DTEND;TZID={zone}:20261130T093000"),
        )
}

/// One part of a zone block, from 1601 as Outlook writes it.
fn part(name: &str, time: &str, from: &str, to: &str, rule: &str) -> String {
    let rule = match rule {
        "" => String::new(),
        rule => format!("RRULE:FREQ=YEARLY;INTERVAL=1;{rule}\r\n"),
    };
    format!("BEGIN:{name}\r\nDTSTART:16010101T{time}\r\nTZOFFSETFROM:{from}\r\nTZOFFSETTO:{to}\r\n{rule}END:{name}\r\n")
}

/// `event` in a calendar that has a zone block of this name.
fn under(event: &str, zone: &str, parts: &str) -> String {
    let block = format!("BEGIN:VTIMEZONE\r\nTZID:{zone}\r\n{parts}END:VTIMEZONE\r\n");
    event.replace("BEGIN:VEVENT", &format!("{block}BEGIN:VEVENT"))
}

/// The parts Outlook writes for Eastern time, with this offset in winter.
fn eastern(winter: &str) -> String {
    let standard = part(
        "STANDARD",
        "020000",
        "-0400",
        winter,
        "BYDAY=1SU;BYMONTH=11",
    );
    let daylight = part("DAYLIGHT", "020000", winter, "-0400", "BYDAY=2SU;BYMONTH=3");
    standard + &daylight
}

/// The same event under the zone block an Outlook export writes.
fn outlook(winter: &str) -> String {
    let zone = "Eastern Standard Time";
    under(&zoned(zone), zone, &eastern(winter))
}

/// The calendars that try a zone block, by path.
fn block_cases(path: &str) -> Option<String> {
    let eastern_zone = "Eastern Standard Time";
    let india = "India Standard Time";
    let fixed = |name: &str| part(name, "000000", "+0530", "+0530", "");
    let text = match path {
        // Over 16 MiB, in lines Python reads fast.
        "/large.ics" => {
            let pad = format!("X-PAD:{}\r\n", "a".repeat(1024));
            EVENT.replace("SUMMARY:", &(pad.repeat(17 * 1024) + "SUMMARY:"))
        }
        // Python strips the slash, so this block wins over the table.
        "/slash-block.ics" => under(
            &zoned(eastern_zone),
            "/Eastern Standard Time",
            &eastern("+0300"),
        ),
        // No event uses the block.
        "/unused-block.ics" => under(EVENT, eastern_zone, &eastern("+0300")),
        "/fixed.ics" => under(&zoned(india), india, &fixed("STANDARD")),
        "/two-fixed.ics" => under(
            &zoned(india),
            india,
            &(fixed("STANDARD") + &fixed("DAYLIGHT")),
        ),
        "/no-from.ics" => under(
            EVENT,
            india,
            &fixed("STANDARD").replace("TZOFFSETFROM:+0530\r\n", ""),
        ),
        // The clocks change on the last Sunday of the month.
        "/last-sunday.ics" => {
            let zone = "W. Europe Standard Time";
            let standard = part(
                "STANDARD",
                "030000",
                "+0200",
                "+0100",
                "BYDAY=-1SU;BYMONTH=10",
            );
            let daylight = part(
                "DAYLIGHT",
                "020000",
                "+0100",
                "+0200",
                "BYDAY=-1SU;BYMONTH=3",
            );
            under(&zoned(zone), zone, &(standard + &daylight))
        }
        // A daily series with an end, and one day taken out.
        "/until.ics" | "/exdate.ics" => {
            let out = if path == "/until.ics" {
                "20261127"
            } else {
                "20261130"
            };
            zoned(eastern_zone).replace("20261130", "20261123").replace(
                "SUMMARY:",
                &format!("RRULE:FREQ=DAILY;UNTIL=20261202T000000Z\r\nEXDATE;TZID={eastern_zone}:{out}T083000\r\nSUMMARY:"),
            )
        }
        // Each end of an event in its own zone, under a block that differs.
        "/mixed-zones.ics" => {
            let zone = eastern_zone;
            let event = |uid: &str, times: &str| {
                format!("BEGIN:VEVENT\r\nUID:{uid}\r\n{times}\r\nSUMMARY:Synthetic {uid}\r\nEND:VEVENT\r\n")
            };
            let events = event(
                "utc-end",
                &format!("DTSTART;TZID={zone}:20261130T083000\r\nDTEND:20261130T103000Z"),
            ) + &event(
                "utc-start",
                &format!("DTSTART:20261130T120000Z\r\nDTEND;TZID={zone}:20261130T163000"),
            ) + &event(
                "series",
                &format!("DTSTART;TZID={zone}:20261123T170000\r\nDTEND;TZID=Europe/London:20261123T150000\r\nRRULE:FREQ=DAILY;COUNT=10"),
            );
            let calendar = format!("BEGIN:VCALENDAR\r\n{events}END:VCALENDAR\r\n");
            let block = format!(
                "BEGIN:VTIMEZONE\r\nTZID:{zone}\r\n{}END:VTIMEZONE\r\n",
                eastern("+0300")
            );
            calendar.replacen("BEGIN:VEVENT", &(block + "BEGIN:VEVENT"), 1)
        }
        // A UTC end in the second showing of an hour of the block's clock.
        // Python adds the length to the start on that clock: 15:30Z, not 14:30Z.
        "/repeated-hour.ics" => {
            let zone = eastern_zone;
            let standard = part(
                "STANDARD",
                "180000",
                "+0400",
                "+0300",
                "BYDAY=-1MO;BYMONTH=11",
            );
            let daylight = part(
                "DAYLIGHT",
                "020000",
                "+0300",
                "+0400",
                "BYDAY=2SU;BYMONTH=3",
            );
            let event = EVENT
                .replace(
                    "DTSTART:20261130T130000Z",
                    &format!("DTSTART;TZID={zone}:20261130T160000"),
                )
                .replace("DTEND:20261130T140000Z", "DTEND:20261130T143000Z");
            under(&event, zone, &(standard + &daylight))
        }
        _ => return None,
    };
    Some(text)
}

/// The status line with its headers, and the body, of each path of the
/// loopback calendar server.
fn answer(path: &str) -> (&'static str, Vec<u8>) {
    let ok = "200 OK";
    // A link with a query and no slash before it asks for this path.
    if path == "/?feed=work" {
        return (ok, EVENT.as_bytes().to_vec());
    }
    let path = path.split('?').next().unwrap_or_default();
    if let Some(text) = block_cases(path) {
        return (ok, text.into_bytes());
    }
    match path {
        "/empty.ics" => (ok, Vec::new()),
        "/page.ics" => (ok, b"<!doctype html><p>Sign in to go on</p>".to_vec()),
        "/words.ics" => (ok, b"not a calendar\n".to_vec()),
        "/cut.ics" => (ok, b"BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\n".to_vec()),
        // One whole event, and the calendar never closes.
        "/open.ics" => (ok, EVENT.replace("END:VCALENDAR\r\n", "").into_bytes()),
        "/marked.ics" => (ok, [b"\xef\xbb\xbf", EVENT.as_bytes()].concat()),
        "/latin.ics" => (
            ok,
            [
                EVENT
                    .replace("Synthetic review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n", "Caf")
                    .as_bytes(),
                b"\xe9\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
            ]
            .concat(),
        ),
        "/good.ics" | "/good.ics?web-log" => (ok, EVENT.as_bytes().to_vec()),
        "/partial.ics" => (ok, EVENT.replace("END:VCALENDAR\r\n", "END:V").into_bytes()),
        "/weekly.ics" => (ok, weekly().into_bytes()),
        "/unknown.ics" => (ok, zoned("Synthetic/Nowhere").into_bytes()),
        "/deep.ics" => (ok, nested().into_bytes()),
        "/zone.ics" => (ok, zoned("Eastern Standard Time").into_bytes()),
        "/outlook.ics" => (ok, outlook("-0500").into_bytes()),
        "/other-block.ics" => (ok, outlook("+0300").into_bytes()),
        "/moved.ics" => ("302 Found\r\nLocation: /good.ics", Vec::new()),
        "/loop.ics" => ("302 Found\r\nLocation: /loop.ics", Vec::new()),
        "/denied.ics" => ("401 Unauthorized", b"denied".to_vec()),
        // Tomorrow's event, in a calendar inside a calendar.
        "/nested.ics" => (
            ok,
            format!(
                "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:synthetic\r\n{}END:VCALENDAR\r\n",
                EVENT.replace("20261130", "20261201")
            )
            .into_bytes(),
        ),
        "/card.ics" => (ok, b"BEGIN:VCARD\r\nVERSION:4.0\r\nEND:VCARD\r\n".to_vec()),
        _ => ("404 Not Found", b"missing".to_vec()),
    }
}

fn weekly() -> String {
    let rule = |name: &str, month: &str, week: &str, from: &str, to: &str| {
        format!(
            "BEGIN:{name}\r\nDTSTART:16010101T020000\r\nTZOFFSETFROM:{from}\r\nTZOFFSETTO:{to}\r\nRRULE:FREQ=YEARLY;BYDAY={week}SU;BYMONTH={month}\r\nEND:{name}\r\n"
        )
    };
    let zone = "Eastern Standard Time";
    format!(
        "BEGIN:VCALENDAR\r\nBEGIN:VTIMEZONE\r\nTZID:{zone}\r\n{}{}END:VTIMEZONE\r\nBEGIN:VEVENT\r\nUID:weekly\r\nDTSTART;TZID={zone}:20261026T090000\r\nDTEND;TZID={zone}:20261026T093000\r\nRRULE:FREQ=WEEKLY\r\nSUMMARY:Synthetic weekly\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        rule("STANDARD", "11", "1", "-0400", "-0500"),
        rule("DAYLIGHT", "3", "2", "-0500", "-0400"),
    )
}

fn nested() -> String {
    let event = |uid: &str, hour: &str| {
        format!(
            "BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTART:20261130T{hour}0000Z\r\nDTEND:20261130T{hour}3000Z\r\nSUMMARY:Synthetic {uid}\r\nEND:VEVENT\r\n"
        )
    };
    let calendar = |body: String| format!("BEGIN:VCALENDAR\r\n{body}END:VCALENDAR\r\n");
    let inner = calendar(event("inner", "15") + &calendar(event("deep", "16")));
    calendar(format!(
        "X-WR-TIMEZONE:America/Toronto\r\n{}{inner}",
        event("outer", "14")
    ))
}

fn reply(mut stream: std::net::TcpStream) {
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let mut reader = BufReader::new(&mut stream);
    let mut first = String::new();
    let _ = reader.read_line(&mut first);
    let path = first.split(' ').nth(1).unwrap_or_default().to_owned();
    let mut line = String::new();
    while reader.read_line(&mut line).is_ok_and(|bytes| bytes > 2) {
        line.clear();
    }
    if matches!(path.as_str(), "/trickle.ics" | "/stall.ics") {
        // The event in four pieces. Each pause is under the 30 seconds of
        // one step, and together they are over it. `stall` stops for longer.
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            EVENT.len(),
        );
        let _ = stream.write_all(head.as_bytes());
        let pause = if path == "/stall.ics" { 45 } else { 12 };
        for (at, piece) in EVENT.as_bytes().chunks(EVENT.len() / 4 + 1).enumerate() {
            if at > 0 {
                std::thread::sleep(std::time::Duration::from_secs(pause));
            }
            if stream.write_all(piece).is_err() {
                return;
            }
        }
        return;
    }
    COUNTS.lock().unwrap().push(path.clone());
    if let Some((status, header)) = match path.as_str() {
        // The status is enough: this body never comes.
        "/denied-stall.ics" => Some(("401 Unauthorized", "")),
        // `urllib` reads this body before it follows.
        "/moved-stall.ics" => Some(("302 Found", "Location: /empty.ics\r\n")),
        _ => None,
    } {
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\n{header}Content-Length: 100\r\nConnection: close\r\n\r\n",
        );
        std::thread::sleep(std::time::Duration::from_secs(45));
        return;
    }
    if path == "/slow.ics" {
        // Longer than the 30 seconds each side gives a calendar.
        std::thread::sleep(std::time::Duration::from_secs(45));
        return;
    }
    let (status, body) = answer(&path);
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len(),
    );
    let _ = stream.write_all(&body);
}

/// The path of each request the server got.
static COUNTS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn requests(path: &str) -> usize {
    COUNTS.lock().unwrap().iter().filter(|p| *p == path).count()
}

// The recorded inputs use this authority. Each nextest process needs its own
// listener because a slow subscription can outlive another test's timeout.
const RECORDED_BASE: &str = "http://127.0.0.1:47371";

fn serve() -> String {
    static ADDRESS: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ADDRESS.get_or_init(listen).clone()
}

fn listen() -> String {
    let listener = loop {
        let socket = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        // The refused-link case expects no listener on this port.
        if socket.local_addr().unwrap().port() != 47_372 {
            break socket;
        }
    };
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().map_while(Result::ok) {
            // A path that never answers must not hold up the next one.
            std::thread::spawn(move || reply(stream));
        }
    });
    format!("http://{address}")
}

fn home(id: String, calendars: String, cli: &'static [&'static [&'static str]]) -> Home {
    let files: Vec<(&'static str, &'static str)> = vec![
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
        ("day/calendars.yaml", calendars.leak()),
        (
            "work/tasks.yaml",
            "tasks: [{id: t1, title: Alpha task, status: todo, estimate_h: 1}]\n",
        ),
    ];
    prepare_setup(&Setup {
        id: id.leak(),
        cli,
        files: files.leak(),
    })
}

/// Each run restores the home from its snapshot, so a file goes to both.
fn put(home: &Home, name: &str, content: Option<&[u8]>) {
    let snap = home.home.parent().unwrap().with_file_name("snap");
    for dir in [home.home.clone(), snap.join("home")] {
        match content {
            Some(bytes) => std::fs::write(dir.join(name), bytes).unwrap(),
            None => std::fs::create_dir_all(dir.join(name)).unwrap(),
        }
    }
}

/// A home whose one calendar is the link to `address`.
fn linked(name: &str, address: &str) -> Home {
    let calendars = "calendars:\n- {kind: ics, url: 'env:SYNTHETIC_ICS'}\n".to_owned();
    let mut home = home(format!("calendar-link-{name}"), calendars, &[]);
    home.aliases.push((serve(), RECORDED_BASE));
    with_env(&mut home, "SYNTHETIC_ICS", address);
    home
}

#[test]
fn a_subscribed_link_is_like_python() {
    std::thread::scope(subscription_cases);
}

fn subscription_cases<'scope>(scope: &'scope std::thread::Scope<'scope, '_>) {
    strict(NOW);
    let base = serve();
    for name in [
        "empty",
        "page",
        "words",
        "cut",
        "open",
        "partial",
        "marked",
        "latin",
        "zone",
        "outlook",
        "other-block",
        "mixed-zones",
        "repeated-hour",
        "slash-block",
        "unused-block",
        "fixed",
        "two-fixed",
        "no-from",
        "last-sunday",
        "until",
        "exdate",
        "card",
        "gone",
        "moved",
        "loop",
        "denied",
        "slow",
        "large",
        "trickle",
        "stall",
        "denied-stall",
        "moved-stall",
    ] {
        let h = linked(name, &format!("{base}/{name}.ics"));
        if name == "card" {
            let args = ["day", "plan"];
            // Retain the historical, empty Python plan as a control.
            if recording() {
                let key = oracle::next_case();
                let start = oracle::start(&h, &args);
                let want = observe(&h, &args, &Side::Python);
                oracle::record(
                    &key,
                    serde_json::json!({"start":start,"args":oracle::portable_args(&h,&args),"label":"link card","served":true,"python":oracle::result(&want)}),
                );
            } else {
                let case = oracle::replay_case(&h, &args, "link card");
                assert_eq!(case["python"]["code"], 0);
            }
            common::restore(&h);
            let mut cmd = std::process::Command::new(common::BIN);
            common::base(&mut cmd, &h);
            let before = requests("/card.ics");
            let out = cmd.args(args).output().unwrap();
            assert_eq!(out.status.code(), Some(1), "{out:?}");
            assert_eq!(requests("/card.ics"), before + 1);
            assert_eq!(String::from_utf8(out.stderr).unwrap(),"error: day/calendars.yaml, item 1, line 1: invalid calendar component at key BEGIN (fix: restore it from a backup). Nothing was changed.\n");
            continue;
        }
        // Allocate recorded keys on the test thread in their original order.
        // Each slow response has its own connection and synthetic home.
        if !recording() && matches!(name, "slow" | "trickle" | "stall" | "moved-stall") {
            let label = format!("link {name}");
            let args = ["day", "plan"];
            let case = oracle::replay_case(&h, &args, &label);
            let pin = common::pin_here();
            scope.spawn(move || {
                pin();
                let direct = observe(&h, &args, &Side::Native);
                oracle::compare(&case, &direct, true, &label);
            });
            continue;
        }
        compare_live(&h, &["day", "plan"], true, &format!("link {name}"));
        // `urllib` is sent to one address at most four times after the first.
        if name == "loop" && !recording() {
            assert_eq!(requests("/loop.ics"), 5);
        }
    }
    // Nothing listens on this port.
    let h = linked("refused", "http://127.0.0.1:47372/calendar.ics");
    compare_live(&h, &["day", "plan"], true, "link refused");
    // The token of a link is in no output.
    let address = format!("{base}/words.ics?token=synthetic-link-token");
    let h = linked("token", &address);
    compare_live(&h, &["day", "plan"], true, "link token");
    for args in [["day", "next"], ["work", "focus"]] {
        for name in ["words", "zone"] {
            let h = linked(
                &format!("{}-{name}", args[1]),
                &format!("{base}/{name}.ics"),
            );
            compare_live(&h, &args, true, &format!("link {name} {}", args[1]));
        }
    }
    // A link typed into the file as plain text is never fetched.
    let calendars = format!("calendars:\n- {{kind: ics, url: '{RECORDED_BASE}/words.ics'}}\n");
    let h = home("calendar-link-literal".to_owned(), calendars, &[]);
    compare_live(&h, &["day", "plan"], true, "link literal");
    // A link with a query right after its host, with a meeting on this day.
    let h = linked("query", &format!("{base}?feed=work"));
    compare_live(&h, &["day", "plan"], true, "link query");
    assert!(requests("/?feed=work") > 0);
    for name in ["weekly", "unknown"] {
        let h = linked(name, &format!("{base}/{name}.ics"));
        compare_live(&h, &["day", "plan"], true, &format!("link {name}"));
    }
    // A local file listed after a subscription is read after the fetch.
    let calendars =
        "calendars:\n- {kind: ics, url: 'env:SYNTHETIC_ICS'}\n- {kind: ics, path: '~/cal.ics'}\n";
    let mut h = home(
        "calendar-link-then-file".to_owned(),
        calendars.to_owned(),
        &[],
    );
    h.aliases.push((base.clone(), RECORDED_BASE));
    with_env(&mut h, "SYNTHETIC_ICS", &format!("{base}/empty.ics"));
    put(&h, "cal.ics", Some(EVENT.as_bytes()));
    compare_live(&h, &["day", "plan"], true, "link then file");

    let h = linked("deep", &format!("{base}/deep.ics"));
    let before = requests("/deep.ics");
    let (plan, _) = compare_live(&h, &["day", "plan"], true, "nested calendar");
    assert!(plan.stdout.contains("3 meeting(s)"), "{plan:?}");
    // Recording runs Python, native and the console. Replay runs native once.
    if !recording() {
        assert_eq!(requests("/deep.ics"), before + 1);
    }
}

#[test]
fn a_calendar_zone_preserves_the_second_0130() {
    common::strict_here("2026-11-01T05:00:00");
    let h = prepare_setup(&Setup {
        id: "calendar-second-0130",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\nwork_days: [0, 1, 2, 3, 4, 5, 6]\nwork_start: '05:00'\n"),
            ("day/calendars.yaml", "calendars:\n- {kind: ics, path: '~/fold.ics'}\n"),
        ],
    });
    let calendar = "BEGIN:VCALENDAR\r\nX-WR-TIMEZONE:America/Toronto\r\nBEGIN:VEVENT\r\nUID:second\r\nDTSTART:20261101T063000Z\r\nDTEND:20261101T070000Z\r\nSUMMARY:Synthetic review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let args = ["day", "plan"];
    let observe_plan = |side| {
        let result = observe(&h, &args, &side);
        assert_eq!(result.code, Some(0), "{result:?}");
        let bytes = std::fs::read(h.data.join("day/plan-2026-11-01.json")).unwrap();
        let plan: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        serde_json::json!({"result": oracle::result(&result), "plan": plan})
    };
    let recorded = |key: &str, text: &str| {
        put(&h, "fold.ics", Some(text.as_bytes()));
        oracle::answer(
            key,
            serde_json::json!([oracle::start(&h, &args), text]),
            || observe_plan(Side::Python),
        )
    };
    // The pinned expander loses the fold with X-WR-TIMEZONE. Record that
    // behavior alongside the same UTC event without a calendar default.
    let utc = recorded(
        "fold/utc",
        &calendar.replace("X-WR-TIMEZONE:America/Toronto\r\n", ""),
    );
    let toronto = recorded("fold/toronto", calendar);
    let native = observe_plan(Side::Native);
    let start = "/plan/meetings/0/start";
    assert_eq!(toronto.pointer(start).unwrap(), "2026-11-01T05:30+00:00");
    assert_eq!(native.pointer(start).unwrap(), "2026-11-01T06:30+00:00");
    assert_eq!(native, utc, "an explicit UTC instant must survive the fold");

    let duration = calendar.replace("DTEND:20261101T070000Z", "DURATION:PT15M");
    let control = recorded(
        "fold/utc-duration",
        &duration.replace("X-WR-TIMEZONE:America/Toronto\r\n", ""),
    );
    assert_eq!(control.pointer(start).unwrap(), "2026-11-01T06:30+00:00");
    assert_eq!(
        control["plan"]["meetings"][0]["end"],
        "2026-11-01T06:45+00:00"
    );
    for extra in ["", "RRULE:FREQ=DAILY;COUNT=1\r\n"] {
        let event = duration.replace("SUMMARY:", &format!("{extra}SUMMARY:"));
        put(&h, "fold.ics", Some(event.as_bytes()));
        assert_eq!(observe_plan(Side::Native), control, "{extra}");
    }
}

/// A day end claims the day and then reads its calendars, so it stays native
/// for a nested calendar and for a link that is no link.
#[test]
fn a_day_end_with_a_subscribed_calendar_is_like_python() {
    strict(NOW);
    let base = serve();
    for (name, link) in [
        ("nested", format!("{base}/nested.ics")),
        ("not-a-link", "synthetic-not-a-link".to_owned()),
    ] {
        let calendars = "calendars:\n- {kind: ics, url: 'env:SYNTHETIC_ICS'}\n".to_owned();
        let mut h = home(format!("calendar-end-{name}"), calendars, &[]);
        h.aliases.push((base.clone(), RECORDED_BASE));
        with_env(&mut h, "SYNTHETIC_ICS", &link);
        let start = oracle::start(&h, &["day", "end"]);
        let want = oracle::answer(&format!("end-{name}"), start, || {
            end_result(&h, &Side::Python)
        });
        assert_eq!(want["code"], 0, "{name}");
        assert_eq!(end_result(&h, &Side::Native), want, "end {name}");
    }
}

/// `day end` saves when the PM update's file last changed, by the real
/// clock. So the saved day file is compared as text, with that time masked
/// after its form is checked.
fn end_result(h: &Home, side: &Side) -> serde_json::Value {
    const WORK: &str = "day/work-2026-11-30.json";
    let mut got = oracle::result(&observe(h, &["day", "end"], side));
    for row in got["files"].as_array_mut().unwrap() {
        if row.as_str().unwrap().starts_with(WORK) {
            *row = WORK.into();
        }
    }
    let text = std::fs::read_to_string(h.data.join(WORK)).unwrap();
    // Intentional difference (#1): the saved work day says its schema version
    // and when it was written.
    let mut work: serde_json::Value = serde_json::from_str(&common::before_schema(&text)).unwrap();
    let shape: String = work["end"]["pm"]["updated_at"]
        .as_str()
        .unwrap()
        .chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect();
    assert_eq!(shape, "0000-00-00T00:00+00:00", "{text}");
    work["end"]["pm"]["updated_at"] = "<file time>".into();
    let folder = h._dir.path().canonicalize().unwrap();
    got["work"] = work
        .to_string()
        .replace(folder.to_str().unwrap(), "<root>")
        .replace(h._dir.path().to_str().unwrap(), "<root>")
        .into();
    got
}

/// A case name, the path in `calendars.yaml`, and what to make there: a
/// folder (`Some(None)`), a file (`Some(Some(bytes))`) or nothing.
type Local = (&'static str, &'static str, Option<Option<Vec<u8>>>);

/// Local paths Python reads or notes, and the file each one needs.
fn local_cases() -> Vec<Local> {
    let mut cases = vec![
        ("folder", "~/cal.d", Some(None)),
        ("empty", "~/cal.ics", Some(Some(Vec::new()))),
        (
            "marked",
            "~/cal.ics",
            Some(Some([b"\xef\xbb\xbf", EVENT.as_bytes()].concat())),
        ),
        (
            "bytes",
            "~/cal.ics",
            Some(Some(b"BEGIN:VCALENDAR\xff".to_vec())),
        ),
        (
            "words",
            "~/cal.ics",
            Some(Some(b"not a calendar\n".to_vec())),
        ),
        (
            "open",
            "~/cal.ics",
            Some(Some(EVENT.replace("END:VCALENDAR\r\n", "").into_bytes())),
        ),
        (
            "partial",
            "~/cal.ics",
            Some(Some(
                EVENT.replace("END:VCALENDAR\r\n", "END:V").into_bytes(),
            )),
        ),
        ("relative", "Cargo.toml", None),
        ("relative-gone", "no-such-calendar.ics", None),
        ("other-user", "~no-such-user-here/cal.ics", None),
        ("denied", "/proc/1/environ", None),
    ];
    // A machine with no `/proc` leaves that case out. It is the last one, so
    // the order of the recorded answers stays the same.
    if !std::path::Path::new("/proc/1/environ").exists() {
        cases.pop();
    }
    cases
}

#[test]
fn a_local_file_that_gives_no_calendar_is_like_python() {
    strict(NOW);
    for (name, path, content) in local_cases() {
        let calendars = format!("calendars:\n- {{kind: ics, path: '{path}'}}\n");
        let h = home(format!("calendar-file-{name}"), calendars, &[]);
        if let Some(content) = content {
            let file = path.trim_start_matches("~/");
            put(&h, file, content.as_deref());
        }
        compare_live(&h, &["day", "plan"], true, &format!("file {name}"));
    }
}

const START: &[&str] = &["start", "--no-watch", "--no-web"];

/// A home in daily use, so `start` itself is native: only the calendar varies.
#[test]
fn a_start_with_an_unreadable_calendar_is_like_python() {
    strict(NOW);
    for (name, path, content) in local_cases() {
        let calendars = format!("calendars:\n- {{kind: ics, path: '{path}'}}\n");
        let files: Vec<(&'static str, &'static str)> = vec![
            (".plaintext", ""),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t1\n  title: Alpha task\n  status: open\n  source: user\n",
            ),
            ("day/calendars.yaml", calendars.leak()),
        ];
        let setup = Setup {
            id: format!("calendar-start-{name}").leak(),
            cli: &[&["init"]],
            files: files.leak(),
        };
        let mut h = refresh::home(setup, false);
        native_checkout(&mut h);
        if let Some(content) = content {
            put(&h, path.trim_start_matches("~/"), content.as_deref());
        }
        refresh::same(&h, START, false, &format!("calendar-{name}"));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn web_log_fetches_the_calendar_before_taking_the_mode_lock() {
    strict(NOW);
    let path = "/good.ics?web-log";
    let mut h = linked("web-log", &format!("{}{path}", serve()));
    native_checkout(&mut h);
    let lock = h.data.join(careerbrew_vault::lock::MODE_LOCK);
    let held = careerbrew_vault::lock::acquire_exact(&lock).unwrap();
    let child = common::native_command(&h, &["__web-daylog"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let waiting = common::waiting_on_lock(&child, &lock);
    let fetched = requests(path);
    drop(held);
    let output = child.wait_with_output().unwrap();
    assert!(waiting && output.status.success(), "{output:?}");
    assert!(fetched > 0, "calendar GET must precede the first write");
}

#[test]
fn day_next_unlocks_during_get_and_rejects_changed_settings() {
    use std::time::{Duration, Instant};
    strict(NOW);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let h = linked(
        "slow-next",
        &format!("http://{}/test.ics", listener.local_addr().unwrap()),
    );
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut request = String::new();
        BufReader::new(&mut socket).read_line(&mut request).unwrap();
        assert!(request.starts_with("GET "));
        tx.send(()).unwrap();
        std::thread::sleep(Duration::from_secs(5));
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{EVENT}",
            EVENT.len()
        )
        .unwrap();
    });
    let child = common::native_command(&h, &["day", "next"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    rx.recv_timeout(Duration::from_secs(10))
        .expect("calendar GET");
    let start = Instant::now();
    let lock = careerbrew_vault::lock::acquire_parent(&h.data.join("day/plan.json")).unwrap();
    let waited = start.elapsed();
    std::fs::write(h.data.join("day/calendars.yaml"), "calendars: []\n").unwrap();
    drop(lock);
    let output = child.wait_with_output().unwrap();
    assert!(
        waited < Duration::from_secs(1),
        "directory waited {waited:?}"
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let message = String::from_utf8_lossy(&output.stdout);
    assert!(
        message.contains("settings changed during the calendar read"),
        "{message}"
    );
    assert!(message.contains("Run the command again"), "{message}");
    assert!(!h.data.join("day/plan-2026-11-30.json").exists());
}

#[test]
fn a_calendar_settings_change_gives_only_the_current_web_request_a_reload_hint() {
    use careerbrew_day::meetings::{self, CalendarRead, SubscriptionSettings};
    strict(NOW);
    let h = home(
        "changed-settings".into(),
        "calendars:\n- {kind: ics, url: 'env:SYNTHETIC_ICS'}\n".into(),
        &[],
    );
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), create)
    };
    let store = careerbrew_vault::store::Store::new(&h.data, false, &keys);
    meetings::forget_link();
    let settings = SubscriptionSettings::capture(&store, &h.data)
        .unwrap()
        .unwrap();
    std::fs::write(
        h.data.join("settings.yaml"),
        "timezone: Etc/UTC\nrun_pages: true\n",
    )
    .unwrap();
    assert!(settings.unchanged(&store, &h.data).is_none());
    let message = meetings::link_stop(CalendarRead::Web);
    assert!(message.contains("settings changed during the calendar read"));
    assert!(message.contains("Reload the page"));
    meetings::forget_link();
    assert!(!meetings::link_was_read());
    assert_eq!(meetings::link_stop(CalendarRead::Web), meetings::LINK_STOP);
}
