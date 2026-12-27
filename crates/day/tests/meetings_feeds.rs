//! `meetings::load` on subscribed and refused calendar feeds. The data folder
//! is an environment setting, so these run in their own process.
use careerbrew_day::loader::{calendar, DayPlan};
use careerbrew_day::meetings::{load, Calendar, CalendarRead, Fetch, FILE};
use careerbrew_vault::store::Store;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use tempfile::TempDir;

/// One synthetic home for the whole process.
fn home() -> &'static Path {
    static HOME: OnceLock<TempDir> = OnceLock::new();
    HOME.get_or_init(|| {
        let home = tempfile::tempdir().unwrap();
        std::env::set_var("HOME", home.path());
        std::env::set_var("CAREERBREW_HOME", home.path().join("data"));
        std::env::set_var("CAREERBREW_EVENTS", "off");
        std::env::set_var("CAREERBREW_ENCRYPT", "off");
        std::env::set_var("SYNTH_HTTP_FEED", "http://calendar.invalid/work.ics");
        std::env::remove_var("SYNTH_UNSET_TOKEN");
        std::fs::create_dir(home.path().join("data")).unwrap();
        home
    })
    .path()
}

/// Load one day from a data folder that holds `calendars`.
fn read(name: &str, calendars: &str, started: &AtomicBool) -> Option<Calendar> {
    let root = home().join(name);
    std::fs::create_dir_all(root.join("day")).unwrap();
    std::fs::write(root.join(FILE), calendars).unwrap();
    let keys = |_| unreachable!("plain files need no key");
    let store = Store::new(&root, false, &keys);
    load(
        &store,
        &root,
        &root,
        "UTC",
        20787..20788,
        Some(Vec::new()),
        Some(started),
        Fetch::Strict,
        false,
        &Default::default(),
        CalendarRead::Plan,
    )
}

#[test]
fn outlook_without_a_truthy_token_adds_no_calendar() {
    let root = home().join("outlook");
    std::fs::create_dir_all(root.join("work")).unwrap();
    std::fs::write(
        root.join("work/connectors.yaml"),
        "connectors:
- {kind: outlook, token: 0}
- {kind: outlook, token: 0.0}
- {kind: outlook, token: ''}
- {kind: outlook, token: false}
- {kind: outlook, token: null}
- {kind: outlook, token: []}
- {kind: outlook, token: {}}
- {kind: outlook}
",
    )
    .unwrap();
    let keys = |_| unreachable!("plain files need no key");
    let store = Store::new(&root, false, &keys);
    let mut plan = DayPlan::new(0);
    plan.remote_calendars = true;
    plan.refresh_outlook = true;
    let loaded = calendar(&root, &store, &plan).expect("the planner must stay native");
    assert!(!loaded.connected);
    assert!(loaded.day(plan.day.0).is_empty());
    assert!(loaded.errors_on(plan.day.0).is_empty());
}

/// The planner reads a subscribed `http://` link: the host is tried and not
/// found, where any other request would refuse plain HTTP.
#[test]
fn a_subscribed_http_link_is_fetched() {
    let calendars = "calendars:\n- {kind: ics, url: 'env:SYNTH_HTTP_FEED'}\n";
    let loaded = read("http", calendars, &AtomicBool::new(false)).unwrap();
    // A feed's note is kept for each planned day.
    assert_eq!(loaded.errors_on(20787), ["ics: URLError"]);
}

#[test]
fn a_calendar_link_typed_as_text_is_refused_and_gives_no_meetings() {
    let calendars =
        "calendars:\n- {kind: ics, url: 'https://calendar.example.com/private-abc/basic.ics'}\n";
    let loaded = read("literal", calendars, &AtomicBool::new(false)).unwrap();
    assert!(loaded.day(20787).is_empty());
    assert_eq!(loaded.errors_on(20787), ["ics: SecretError"]);
}

/// Python keeps the zone block of one calendar for the next one.
#[test]
fn a_zone_block_of_one_file_counts_for_the_next() {
    let block = "BEGIN:VTIMEZONE\r\nTZID:/Eastern Standard Time\r\nBEGIN:STANDARD\r\nDTSTART:16010101T020000\r\nTZOFFSETFROM:+0300\r\nTZOFFSETTO:+0300\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n";
    let calendar = |body: &str| format!("BEGIN:VCALENDAR\r\n{body}END:VCALENDAR\r\n");
    let event = "BEGIN:VEVENT\r\nUID:a\r\nDTSTART;TZID=Eastern Standard Time:20261130T100000\r\nSUMMARY:Synthetic\r\nEND:VEVENT\r\n";
    std::fs::write(home().join("block.ics"), calendar(block)).unwrap();
    std::fs::write(home().join("uses.ics"), calendar(event)).unwrap();
    let rows = |names: &[&str]| {
        names.iter().fold("calendars:\n".to_owned(), |text, name| {
            let path = home().join(name);
            format!("{text}- {{kind: ics, path: '{}'}}\n", path.display())
        })
    };
    // A block that no event uses, and an event with no block: both are read.
    for alone in ["block.ics", "uses.ics"] {
        let home = format!("alone-{alone}");
        assert!(read(&home, &rows(&[alone]), &AtomicBool::new(false)).is_some());
    }
    let both = rows(&["block.ics", "uses.ics"]);
    let loaded = read("block-of-another", &both, &AtomicBool::new(false)).unwrap();
    assert_eq!(loaded.day(20787)[0].start_text, "2026-11-30T07:00+00:00");
    let reversed = rows(&["uses.ics", "block.ics"]);
    let loaded = read("uses-first", &reversed, &AtomicBool::new(false)).unwrap();
    assert_eq!(loaded.day(20787)[0].start_text, "2026-11-30T15:00+00:00");
}

#[test]
fn a_refused_feed_hands_over_before_a_token_refresh() {
    let feed = home().join("work.ics");
    let calendars = format!(
        "calendars:\n- {{kind: ics, path: '{}'}}\n- {{kind: graph, auth: device, token: 'env:SYNTH_UNSET_TOKEN'}}\n",
        feed.display()
    );
    let write = |zone: &str| {
        std::fs::write(&feed, format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART;TZID={zone}:20261130T100000\r\nDTEND;TZID={zone}:20261130T110000\r\nSUMMARY:Synthetic\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n")).unwrap();
    };
    // A feed that parses reaches the refresh.
    write("America/Toronto");
    let started = AtomicBool::new(false);
    assert!(read("refused", &calendars, &started).is_some());
    assert!(started.load(Ordering::Relaxed));
    // An unknown name is floating. An invalid time still stops before refresh.
    write("Synthetic Standard Time");
    let started = AtomicBool::new(false);
    assert!(read("refused", &calendars, &started).is_some());
    assert!(started.load(Ordering::Relaxed));
    let text = std::fs::read_to_string(&feed).unwrap();
    std::fs::write(&feed, text.replace("T100000", "T250000")).unwrap();
    let started = AtomicBool::new(false);
    assert!(read("refused", &calendars, &started).is_none());
    assert!(!started.load(Ordering::Relaxed));
}
