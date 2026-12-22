//! The native day watcher loop (#1421). The expected answers are Python's,
//! recorded by `tests/oracles/day_watch_loop.py`. Every home is synthetic,
//! and the only "Python" is a script that counts its starts.
use careerbrew_day::watch::{in_work_hours, next_wait};
use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");

fn record() -> Value {
    serde_json::from_str(include_str!("common/oracle/watch_loop.json")).unwrap()
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// What `careerbrew init` writes, as plain files.
struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let home = Home {
            dir: tempfile::tempdir().unwrap(),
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
            home.write(name, &fs::read_to_string(example).unwrap());
        }
        home.write("day/watch.json", "{\"state\": \"on\"}");
        // Each start appends one line and saves a new cycle, as a turn does.
        let script = home.dir.path().join("python");
        fs::write(
            &script,
            "#!/bin/sh\necho \"$*\" >> \"$HOME/python.log\"\n\
             n=$(wc -l < \"$HOME/python.log\")\n\
             printf '{\"state\": \"on\", \"last_cycle\": {\"at\": \"%s\", \"added\": 0}}' \"$n\" > \"$CAREERBREW_HOME/day/watch.json\"\n",
        )
        .unwrap();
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

    fn command(&self, args: &[&str]) -> Command {
        let record = record();
        let mut cmd = Command::new(BIN);
        cmd.args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.path())
            .env("CAREERBREW_HOME", self.data())
            .env("CAREERBREW_NATIVE_REPO", repo())
            .env("CAREERBREW_NATIVE_PYTHON", self.dir.path().join("python"))
            .env("CAREERBREW_NOTIFY", "off")
            .env("CAREERBREW_NOW", record["now"].as_str().unwrap())
            .env("TZ", record["zone"].as_str().unwrap())
            .env("COLUMNS", "80")
            .stdin(Stdio::null());
        cmd
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// One turn of the loop, then it stops.
    fn turn(&self) {
        let out = self.run(&["__day-watch", "--interval=1", "--turns=1"]);
        assert!(out.status.success(), "{out:?}");
    }

    fn python_starts(&self) -> Vec<String> {
        fs::read_to_string(self.dir.path().join("python.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn state(&self) -> Value {
        // A reader can meet a write in progress.
        fs::read_to_string(self.data().join("day/watch.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// The event rows without their clock and usage values.
    fn events(&self) -> Vec<Value> {
        fs::read_to_string(self.data().join("logs/events.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| {
                let mut row: Value = serde_json::from_str(line).unwrap();
                let fields = row.as_object_mut().unwrap();
                for name in ["ts", "v", "cpu_ms", "rss_mb", "ms", "via"] {
                    fields.remove(name);
                }
                row
            })
            .collect()
    }
}

/// A running loop. It is killed when the test ends.
struct Watcher(Child);

impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Watcher {
    fn signal(&self, name: &str) {
        let sent = Command::new("/bin/kill")
            .args([name, &self.0.id().to_string()])
            .status()
            .unwrap();
        assert!(sent.success());
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < end, "timeout: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn start(home: &Home, env: &[(&str, &str)]) -> Watcher {
    let mut cmd = home.command(&["__day-watch"]);
    cmd.envs(env.iter().copied()).stdout(Stdio::null());
    let watcher = Watcher(cmd.spawn().unwrap());
    let pid = u64::from(watcher.0.id());
    until("the watcher starts", || {
        home.state()["pid"].as_u64() == Some(pid)
    });
    watcher
}

#[test]
fn work_hours_and_waits_are_pythons() {
    let record = record();
    for row in record["work_hours"].as_array().unwrap() {
        let text = |name: &str| row[name].as_str().unwrap();
        let now = chrono::NaiveDateTime::parse_from_str(text("now"), "%Y-%m-%dT%H:%M:%S").unwrap();
        let weekends = row["weekends"].as_bool().unwrap();
        assert_eq!(
            in_work_hours(now, text("start"), text("end"), weekends),
            row["work"].as_bool(),
            "{row}"
        );
    }
    let waits = &record["waits"];
    let base = waits["base"].as_u64().unwrap();
    let mut wait = base;
    let seconds: Vec<u64> = waits["added"]
        .as_array()
        .unwrap()
        .iter()
        .map(|added| {
            wait = next_wait(base, wait, added.as_u64().unwrap());
            wait
        })
        .collect();
    assert_eq!(serde_json::json!(seconds), waits["seconds"]);
}

#[test]
fn two_quiet_turns_leave_what_python_leaves() {
    let home = Home::new();
    home.turn();
    home.turn();
    assert_eq!(home.python_starts(), Vec::<String>::new());
    let want = &record()["quiet_turns"];
    let events: Vec<Value> = home
        .events()
        .into_iter()
        .filter(|row| !row["event"].as_str().unwrap().starts_with("day.watch."))
        .collect();
    assert_eq!(serde_json::json!(events), want["events"]);
    let state = home.state();
    assert_eq!(state["last_plan_day"], want["state"]["last_plan_day"]);
    assert_eq!(state["last_inbox"], want["state"]["last_inbox"]);
    assert_eq!(state["last_cycle"]["added"], want["state"]["added"]);
    for file in want["files"].as_array().unwrap() {
        let file = file.as_str().unwrap();
        assert!(home.data().join(file).exists(), "missing {file}");
    }
}

#[test]
fn a_scripted_day_starts_python_at_most_once_a_turn() {
    // A quiet home: no start in 20 turns.
    let quiet = Home::new();
    for _ in 0..20 {
        quiet.turn();
    }
    assert_eq!(quiet.python_starts().len(), 0);
    let cycles = |home: &Home| {
        home.events()
            .iter()
            .filter(|row| row["event"] == "day.cycle")
            .count()
    };
    assert_eq!(cycles(&quiet), 20);
    // A home with a task list: one start a turn, and the log names the steps.
    let busy = Home::new();
    busy.write("work/tasks.yaml", "tasks: []\n");
    let mut logged = 0;
    for turn in 1..=20 {
        let out = busy.run(&["__day-watch", "--interval=1", "--turns=1"]);
        assert!(out.status.success(), "{out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        logged += text
            .matches("steps not native here: feed, evidence")
            .count();
        assert_eq!(busy.python_starts().len(), turn);
    }
    assert_eq!(logged, 20);
    assert!(busy
        .python_starts()
        .iter()
        .all(|argv| argv == "-m careerbrew.day.watch --turn --interval=1"));
}

#[test]
fn a_second_watcher_is_refused_and_signals_stop_the_first() {
    for stop in ["-TERM", "-INT"] {
        let home = Home::new();
        home.write("day/watch.json", "{\"state\": \"paused\"}");
        let mut first = start(&home, &[]);
        let second = home.run(&["__day-watch"]);
        assert_eq!(second.status.code(), Some(1));
        assert_eq!(
            String::from_utf8(second.stdout).unwrap(),
            "error: another watcher is already running (see `careerbrew day watch status`)\n"
        );
        first.signal(stop);
        until("the watcher stops", || {
            first.0.try_wait().unwrap().is_some()
        });
        assert!(first.0.wait().unwrap().success(), "{stop}");
        assert_eq!(home.state()["pid"], Value::Null);
        assert_eq!(home.events().last().unwrap()["event"], "day.watch.stop");
    }
}

#[test]
fn a_code_change_reloads_only_when_the_check_passes() {
    for (precheck, passes) in [("true", true), ("false", false)] {
        let home = Home::new();
        home.write("day/watch.json", "{\"state\": \"paused\"}");
        let code = home.dir.path().join("code");
        fs::create_dir(&code).unwrap();
        fs::write(code.join("a.py"), "a = 1\n").unwrap();
        let watcher = start(
            &home,
            &[
                ("CAREERBREW_CODE_DIR", code.to_str().unwrap()),
                ("CAREERBREW_RELOAD_PRECHECK", precheck),
            ],
        );
        let pid = home.state()["pid"].clone();
        fs::write(code.join("b.py"), "b = 2\n").unwrap();
        watcher.signal("-USR1");
        until("the reload", || {
            let state = home.state();
            if passes {
                state["reloads"] == 1
            } else {
                state["reload_error"].is_string()
            }
        });
        until("the watcher runs", || home.state()["pid"] == pid);
    }
}

#[test]
fn day_watch_on_starts_the_native_loop_once() {
    let home = Home::new();
    home.write("day/watch.json", "{\"state\": \"off\"}");
    let on = || {
        let out = home.run(&["day", "watch", "on"]);
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let first = on();
    let pid = home.state()["pid"].as_u64().unwrap();
    let again = on();
    // The loop is not this test's child: stop it before the asserts.
    let stopped = Command::new("/bin/kill").arg(pid.to_string()).status();
    assert!(stopped.unwrap().success());
    until("the loop stops", || home.state()["pid"].is_null());
    let pause = "Pause any time: careerbrew day watch pause\n";
    assert_eq!(first, format!("day watcher on (pid {pid}). {pause}"));
    assert_eq!(
        again,
        format!("day watcher on (pid {pid}) \u{2014} already running. {pause}")
    );
    assert_eq!(home.python_starts(), Vec::<String>::new());
}
