//! The day watcher builds the standup page before the standup (#39, #100).
//! Every home is synthetic, the clock is fixed, and each pass is a new
//! process, so each case is also a restart of the watcher.

use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
const ON: &str = "standup_prep_minutes: 30\n";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// One standup on Thursday 3 December 2026, times in UTC.
fn ics(start: &str, end: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:s\r\nSUMMARY:Team standup\r\n\
         DTSTART:20261203T{start}00Z\r\nDTEND:20261203T{end}00Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

struct Home {
    dir: tempfile::TempDir,
    zone: &'static str,
    /// The subscribed calendar's address, which the settings name by a
    /// variable: a plain address is not a link the reader takes.
    link: OnceLock<String>,
}

impl Home {
    /// The files `careerbrew init` writes, plus `settings` lines.
    fn new(settings: &str) -> Self {
        let home = Home {
            dir: tempfile::tempdir().unwrap(),
            zone: "UTC",
            link: OnceLock::new(),
        };
        home.write(".plaintext", "");
        for name in [
            "day/calendars.yaml",
            "mail.yaml",
            "profile.yaml",
            "sensitive-terms.txt",
            "settings.yaml",
            "work/sources.yaml",
        ] {
            let example = repo().join("profile/examples").join(name);
            let mut text = fs::read_to_string(example).unwrap();
            if name == "settings.yaml" {
                text.push_str(settings);
            }
            home.write(name, &text);
        }
        home.write("day/watch.json", "{\"state\": \"on\"}");
        // No pass may need Python.
        let script = home.dir.path().join("python");
        fs::write(&script, "#!/bin/sh\necho >> \"$HOME/python.log\"\n").unwrap();
        fs::set_permissions(script, fs::Permissions::from_mode(0o700)).unwrap();
        home
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.data().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A calendar of one meeting on Thursday 3 December 2026, times in UTC.
    fn meeting(&self, start: &str, end: &str) {
        let file = self.dir.path().join("team.ics");
        fs::write(&file, ics(start, end)).unwrap();
        self.write(
            "day/calendars.yaml",
            &format!(
                "calendars:\n  - {{kind: ics, path: '{}'}}\n",
                file.display()
            ),
        );
    }

    fn command(&self, now: &str, args: &[&str]) -> Command {
        let mut cmd = Command::new(BIN);
        cmd.args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.path())
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.data()),
            )
            .env("CAREERBREW_NATIVE_REPO", repo())
            .env("CAREERBREW_NATIVE_PYTHON", self.dir.path().join("python"))
            .env("CAREERBREW_NOTIFY", "off")
            .env("CAREERBREW_NOW", now)
            .env("TZ", self.zone)
            .env("COLUMNS", "80")
            .stdin(Stdio::null());
        if let Some(link) = self.link.get() {
            cmd.env("SYNTHETIC_ICS", link);
        }
        cmd
    }

    /// A calendar subscription on this machine; the count of reads.
    fn subscribe(&self, start: &str, end: &str) -> Arc<AtomicUsize> {
        self.subscribe_after(0, start, end)
    }

    /// The same, but the first `failures` reads get an error.
    fn subscribe_after(&self, failures: usize, start: &str, end: &str) -> Arc<AtomicUsize> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/team.ics", listener.local_addr().unwrap());
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let body = ics(start, end);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let failed = count.fetch_add(1, Ordering::SeqCst) < failures;
                let _ = stream.read(&mut [0; 4096]);
                if failed {
                    let _ = write!(
                        stream,
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    continue;
                }
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        self.link.set(url).unwrap();
        self.write(
            "day/calendars.yaml",
            "calendars:\n  - {kind: ics, url: 'env:SYNTHETIC_ICS'}\n",
        );
        asked
    }

    /// A watcher that runs until `done`, then is stopped. Outside work hours
    /// no turn counts, so `--turns` cannot end it.
    fn watch_until(&self, now: &str, done: impl Fn() -> bool) {
        let mut child = self
            .command(&format!("2026-12-03T{now}"), &["__day-watch"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let end = Instant::now() + Duration::from_secs(60);
        while !done() && Instant::now() < end && child.try_wait().unwrap().is_none() {
            std::thread::sleep(Duration::from_millis(20));
        }
        let in_time = done();
        let _ = child.kill();
        child.wait().unwrap();
        assert!(in_time, "the watcher did not get there");
    }

    /// One watcher pass at `now` on 3 December; returns its log.
    fn pass(&self, now: &str) -> String {
        let log = self.dir.path().join("pass.log");
        let mut child = self
            .command(
                &format!("2026-12-03T{now}"),
                &["__day-watch", "--interval=1", "--turns=1"],
            )
            .stdout(fs::File::create(&log).unwrap())
            .spawn()
            .unwrap();
        let end = Instant::now() + Duration::from_secs(60);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() > end {
                let _ = child.kill();
                panic!("the pass did not end: {:?}", fs::read_to_string(&log));
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(status.success());
        assert!(!self.dir.path().join("python.log").exists(), "Python ran");
        fs::read_to_string(log).unwrap()
    }

    fn state(&self) -> Value {
        serde_json::from_str(&fs::read_to_string(self.data().join("day/watch.json")).unwrap())
            .unwrap()
    }

    fn page(&self) -> PathBuf {
        self.data().join("out/standup.html")
    }

    /// True when the pass just made built the page; removes it, so the next
    /// pass shows whether it builds again.
    fn took_page(&self) -> bool {
        fs::remove_file(self.page()).is_ok()
    }
}

#[test]
fn builds_once_thirty_minutes_before_the_meeting() {
    let home = Home::new(ON);
    home.meeting("1000", "1015");
    home.pass("09:00:00+00:00");
    assert!(!home.took_page());
    let log = home.pass("09:30:00+00:00");
    assert!(log.contains("watcher: standup page built"), "{log}");
    assert!(home.took_page());
    assert_eq!(home.state()["standup_page"], "built");
    home.pass("09:35:00+00:00");
    assert!(!home.took_page(), "a restart built the page again");
    // A meeting moved after the build does not build a second page.
    home.meeting("1400", "1415");
    home.pass("13:45:00+00:00");
    assert!(!home.took_page());
}

#[test]
fn a_day_that_starts_inside_the_window_builds_at_once() {
    let home = Home::new(ON);
    home.meeting("1000", "1015");
    home.pass("10:05:00+00:00");
    assert!(home.took_page());
}

#[test]
fn a_moved_meeting_moves_the_window() {
    let home = Home::new(ON);
    home.meeting("1000", "1015");
    home.pass("09:00:00+00:00");
    home.meeting("1400", "1415");
    home.pass("09:35:00+00:00");
    assert!(!home.took_page(), "built for the old time");
    home.pass("13:30:00+00:00");
    assert!(home.took_page());
}

#[test]
fn an_ended_standup_is_missed_with_the_reason_and_builds_nothing() {
    let home = Home::new(ON);
    home.meeting("1000", "1015");
    let log = home.pass("11:02:00+00:00");
    let reason = "the standup ended at 10:15, and the day watcher looked at 11:02";
    assert!(
        log.contains(&format!("watcher: standup page missed: {reason}")),
        "{log}"
    );
    assert!(!home.took_page());
    assert_eq!(home.state()["standup_page"], "missed");
    assert_eq!(home.state()["standup_reason"], reason);
    let log = home.pass("11:07:00+00:00");
    assert!(!log.contains("standup page"), "{log}");
    let out = home
        .command("2026-12-03T11:10:00+00:00", &["day", "watch", "status"])
        .output()
        .unwrap();
    let out = String::from_utf8(out.stdout).unwrap();
    assert!(
        out.contains(&format!("standup page: missed ({reason})")),
        "{out}"
    );
}

#[test]
fn a_time_zone_change_keeps_the_instant_of_the_standup() {
    let mut home = Home::new(ON);
    home.meeting("1500", "1515");
    home.zone = "America/New_York";
    home.pass("09:00:00-05:00");
    assert!(!home.took_page());
    home.pass("09:30:00-05:00");
    assert!(home.took_page());
}

#[test]
fn the_setting_names_the_time_in_the_standup_zone() {
    let home = Home::new(&format!(
        "{ON}standup_time: '10:00'\nstandup_tz: Europe/Berlin\n"
    ));
    home.pass("08:00:00+00:00");
    assert!(!home.took_page());
    home.pass("08:30:00+00:00");
    assert!(home.took_page());
}

#[test]
fn off_by_default_and_silent_with_no_standup() {
    for settings in ["", ON] {
        let home = Home::new(settings);
        if settings.is_empty() {
            home.meeting("1000", "1015");
        }
        let log = home.pass("09:30:00+00:00");
        assert!(!log.contains("standup"), "{log}");
        assert!(!home.page().exists());
        assert!(home.state().get("standup_page").is_none());
    }
}

/// A later check of the same turn hands it to Python. The page step comes
/// after that hand-over, so it has written nothing when Python starts.
#[test]
fn a_turn_handed_to_python_builds_the_page_only_after_it() {
    // The cycle reads this switch and only Python takes a text there.
    let home = Home::new(&format!(
        "{ON}watch_weekends: maybe\nwatch_interval_s: 3600\n"
    ));
    home.meeting("1000", "1015");
    let script = home.dir.path().join("python");
    fs::write(
        &script,
        "#!/bin/sh\nif [ -e \"$CAREERBREW_HOME/out/standup.html\" ]; then echo after; \
         else echo before; fi >> \"$HOME/python.log\"\n",
    )
    .unwrap();
    home.watch_until("09:30:00+00:00", || home.page().exists());
    let python = fs::read_to_string(home.dir.path().join("python.log")).unwrap();
    assert_eq!(python, "before\n");
}

/// A calendar subscription is asked at most once in the calendar source's
/// gap, also outside work hours, where no cycle runs, and after a restart.
#[test]
fn repeated_passes_ask_a_remote_calendar_once() {
    let home = Home::new(&format!(
        "{ON}work_start: '23:00'\nwork_end: '23:59'\nwatch_interval_s: 1\n"
    ));
    let asked = home.subscribe("1000", "1015");
    let started = Instant::now();
    // About three passes, one second apart.
    home.watch_until("07:00:00+00:00", || {
        asked.load(Ordering::SeqCst) > 0 && started.elapsed() > Duration::from_secs(4)
    });
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    home.watch_until("09:30:00+00:00", || home.page().exists());
    assert_eq!(
        asked.load(Ordering::SeqCst),
        1,
        "the saved read was not used"
    );
    assert!(!home.dir.path().join("python.log").exists());
}

/// A failed read is not the answer for the next 15 minutes.
#[test]
fn a_calendar_read_that_failed_is_tried_again_at_the_next_pass() {
    let home = Home::new(&format!(
        "{ON}work_start: '23:00'\nwork_end: '23:59'\nwatch_interval_s: 1\n"
    ));
    let asked = home.subscribe_after(1, "1000", "1015");
    home.watch_until("09:30:00+00:00", || home.page().exists());
    assert_eq!(asked.load(Ordering::SeqCst), 2);
}

/// In work hours the cycle reads the calendar, and the page step uses that
/// read.
#[test]
fn the_page_step_uses_the_calendar_read_of_the_cycle() {
    let home = Home::new(ON);
    let asked = home.subscribe("1000", "1015");
    let status = home
        .command("2026-12-03T09:30:00+00:00", &["__day-watch", "--turns=1"])
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    assert!(!home.dir.path().join("python.log").exists());
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    assert!(home.took_page());
}

/// The standup is on 3 December in its own zone while this machine is still
/// on 2 December.
#[test]
fn status_shows_a_missed_standup_by_the_date_of_the_standup_zone() {
    let home = Home::new(&format!(
        "{ON}standup_time: '10:00'\nstandup_tz: Pacific/Kiritimati\n"
    ));
    let now = "2026-12-02T22:00:00+00:00";
    let status = home
        .command(now, &["__day-watch", "--interval=1", "--turns=1"])
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(home.state()["standup_day"], "2026-12-03");
    let out = home
        .command(now, &["day", "watch", "status"])
        .output()
        .unwrap();
    let out = String::from_utf8(out.stdout).unwrap();
    assert!(out.contains("standup page: missed ("), "{out}");
}
