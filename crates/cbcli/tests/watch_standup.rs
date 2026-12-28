//! The day watcher builds the standup page before the standup (#39, #100).
//! Every home is synthetic, the clock is fixed, and each pass is a new
//! process, so each case is also a restart of the watcher.

use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
const ON: &str = "standup_prep_minutes: 30\n";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

struct Home {
    dir: tempfile::TempDir,
    zone: &'static str,
}

impl Home {
    /// The files `careerbrew init` writes, plus `settings` lines.
    fn new(settings: &str) -> Self {
        let home = Home {
            dir: tempfile::tempdir().unwrap(),
            zone: "UTC",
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
        let ics = self.dir.path().join("team.ics");
        fs::write(
            &ics,
            format!(
                "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:s\r\nSUMMARY:Team standup\r\n\
                 DTSTART:20261203T{start}00Z\r\nDTEND:20261203T{end}00Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
            ),
        )
        .unwrap();
        self.write(
            "day/calendars.yaml",
            &format!("calendars:\n  - {{kind: ics, path: '{}'}}\n", ics.display()),
        );
    }

    fn command(&self, now: &str, args: &[&str]) -> Command {
        let mut cmd = Command::new(BIN);
        cmd.args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.path())
            .env("CAREERBREW_HOME", self.data())
            .env("CAREERBREW_NATIVE_REPO", repo())
            .env("CAREERBREW_NATIVE_PYTHON", self.dir.path().join("python"))
            .env("CAREERBREW_NOTIFY", "off")
            .env("CAREERBREW_NOW", now)
            .env("TZ", self.zone)
            .env("COLUMNS", "80")
            .stdin(Stdio::null());
        cmd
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
