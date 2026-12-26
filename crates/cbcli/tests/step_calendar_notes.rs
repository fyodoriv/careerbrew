//! A calendar that gives a note and no meetings (#2371, #1995): a subscribed
//! link that answers with something else than a calendar, and a local file
//! that cannot be read as one.
mod common;
// A start needs the masked comparison of the refresh: its clock and usage.
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;

use common::{native_checkout, observe, strict, with_env, Home, Setup, Side};
use oracle::{compare_live, prepare_setup};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

const NOW: &str = "2026-11-30T10:00:00";

const EVENT: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:synthetic\r\nBEGIN:VEVENT\r\nUID:one\r\nDTSTART:20261130T130000Z\r\nDTEND:20261130T140000Z\r\nSUMMARY:Synthetic review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

/// The answer of each path of the loopback calendar server.
fn answer(path: &str) -> (&'static str, Vec<u8>) {
    let ok = "200 OK";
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
        "/zone.ics" => (
            ok,
            EVENT
                .replace(
                    "DTSTART:20261130T130000Z",
                    "DTSTART;TZID=Eastern Standard Time:20261130T130000",
                )
                .into_bytes(),
        ),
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

/// A calendar server on this machine; it lives as long as the test process.
/// The port is fixed: the link is part of each recorded case's inputs. So the
/// tests of one process share one server, and a test in another process waits.
fn serve() -> String {
    static ADDRESS: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ADDRESS.get_or_init(listen).clone()
}

fn listen() -> String {
    let started = std::time::Instant::now();
    let listener = loop {
        match TcpListener::bind(("127.0.0.1", 47_371)) {
            Ok(listener) => break listener,
            Err(error) if started.elapsed() > std::time::Duration::from_secs(60) => {
                panic!("the calendar server port stays busy: {error}")
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    };
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().map_while(Result::ok) {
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
            let (status, body) = answer(&path);
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len(),
            );
            let _ = stream.write_all(&body);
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

#[test]
fn a_link_that_gives_no_calendar_is_like_python() {
    strict(NOW);
    let base = serve();
    for name in [
        "empty", "page", "words", "cut", "open", "marked", "latin", "zone", "card", "gone",
    ] {
        let calendars = "calendars:\n- {kind: ics, url: 'env:SYNTHETIC_ICS'}\n".to_owned();
        let mut h = home(format!("calendar-link-{name}"), calendars, &[]);
        with_env(&mut h, "SYNTHETIC_ICS", &format!("{base}/{name}.ics"));
        // A Windows zone name and a vCard are still Python's.
        let served = !matches!(name, "zone" | "card");
        compare_live(&h, &["day", "plan"], served, &format!("link {name}"));
    }
    // A link typed into the file as plain text is never fetched.
    let calendars = format!("calendars:\n- {{kind: ics, url: '{base}/words.ics'}}\n");
    let h = home("calendar-link-literal".to_owned(), calendars, &[]);
    compare_live(&h, &["day", "plan"], true, "link literal");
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
    let mut work: serde_json::Value = serde_json::from_str(&text).unwrap();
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
