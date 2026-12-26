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

use common::{native_checkout, strict, with_env, Home, Setup};
use oracle::{compare_live, prepare_setup};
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

/// The same event under the zone block an Outlook export writes, with this
/// offset in winter.
fn outlook(winter: &str) -> String {
    let zone = "Eastern Standard Time";
    let part = |name: &str, month: &str, sunday: u8, from: &str, to: &str| {
        format!("BEGIN:{name}\r\nDTSTART:16010101T020000\r\nTZOFFSETFROM:{from}\r\nTZOFFSETTO:{to}\r\nRRULE:FREQ=YEARLY;INTERVAL=1;BYDAY={sunday}SU;BYMONTH={month}\r\nEND:{name}\r\n")
    };
    let block = format!(
        "BEGIN:VTIMEZONE\r\nTZID:{zone}\r\n{}{}END:VTIMEZONE\r\n",
        part("STANDARD", "11", 1, "-0400", winter),
        part("DAYLIGHT", "3", 2, winter, "-0400"),
    );
    zoned(zone).replace("BEGIN:VEVENT", &format!("{block}BEGIN:VEVENT"))
}

/// The status line with its headers, and the body, of each path of the
/// loopback calendar server.
fn answer(path: &str) -> (&'static str, Vec<u8>) {
    let ok = "200 OK";
    match path.split('?').next().unwrap_or_default() {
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
        "/good.ics" => (ok, EVENT.as_bytes().to_vec()),
        "/partial.ics" => (ok, EVENT.replace("END:VCALENDAR\r\n", "END:V").into_bytes()),
        "/zone.ics" => (ok, zoned("Eastern Standard Time").into_bytes()),
        "/outlook.ics" => (ok, outlook("-0500").into_bytes()),
        "/other-block.ics" => (ok, outlook("+0300").into_bytes()),
        "/moved.ics" => ("302 Found\r\nLocation: /good.ics", Vec::new()),
        "/loop.ics" => ("302 Found\r\nLocation: /loop.ics", Vec::new()),
        "/denied.ics" => ("401 Unauthorized", b"denied".to_vec()),
        "/card.ics" => (ok, b"BEGIN:VCARD\r\nVERSION:4.0\r\nEND:VCARD\r\n".to_vec()),
        _ => ("404 Not Found", b"missing".to_vec()),
    }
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

/// A calendar server on this machine; it lives as long as the test. The port
/// is fixed: the link is part of each recorded case's inputs.
fn serve() -> String {
    let listener = TcpListener::bind(("127.0.0.1", 47_371)).unwrap();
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
    with_env(&mut home, "SYNTHETIC_ICS", address);
    home
}

#[test]
fn a_subscribed_link_is_like_python() {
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
        "card",
        "gone",
        "moved",
        "loop",
        "denied",
        "slow",
    ] {
        let h = linked(name, &format!("{base}/{name}.ics"));
        // A vCard, and a zone block that is not the named zone, are Python's.
        let served = !matches!(name, "card" | "other-block");
        compare_live(&h, &["day", "plan"], served, &format!("link {name}"));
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
    let calendars = format!("calendars:\n- {{kind: ics, url: '{base}/words.ics'}}\n");
    let h = home("calendar-link-literal".to_owned(), calendars, &[]);
    compare_live(&h, &["day", "plan"], true, "link literal");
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
