//! The test owns the environment, encrypted records and direct child.
//! The application under test handles input, scheduling and shutdown.
use super::synthetic_home::Home;
use careerbrew_vault::{store::Store, synthetic::key_for_data};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};
use wait_timeout::ChildExt;

const LIMIT: Duration = Duration::from_secs(60);
const TICK: Duration = Duration::from_millis(25);

fn binary(name: &str) -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_synthetic-fixture")).with_file_name(name)
}

struct Session {
    child: Child,
    out: PathBuf,
    err: PathBuf,
    deadline: Instant,
}
impl Drop for Session {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

impl Session {
    fn launch(home: &Home, cmd: &mut Command) -> Self {
        Self::launch_at(home, cmd, "2026-11-02T09:00:00-04:00")
    }

    fn launch_at(home: &Home, cmd: &mut Command, now: &str) -> Self {
        let out = home.path().join("stdout");
        let err = home.path().join("stderr");
        let child = cmd
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(home.path().join("records")),
            )
            .env("CAREERBREW_ENCRYPT", "on")
            .env(
                "CAREERBREW_NATIVE_REPO",
                Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap(),
            )
            .env("CAREERBREW_NATIVE_BIN", binary("careerbrew-native"))
            .env("CAREERBREW_NOTIFY", "off")
            .env("CAREERBREW_NOW", now)
            .env("DO_NOT_TRACK", "1")
            .stdin(Stdio::piped())
            .stdout(File::create(&out).unwrap())
            .stderr(File::create(&err).unwrap())
            .spawn()
            .unwrap();
        Self {
            child,
            out,
            err,
            deadline: Instant::now() + LIMIT,
        }
    }

    fn cli(home: &Home, args: &[&str]) -> Self {
        Self::launch(home, home.command(binary("careerbrew-native")).args(args))
    }

    fn until(&mut self, condition: impl Fn() -> bool) {
        while !condition() {
            assert!(
                self.child.try_wait().unwrap().is_none(),
                "application exited before readiness: {}",
                fs::read_to_string(&self.err).unwrap()
            );
            assert!(
                Instant::now() < self.deadline,
                "application readiness timed out"
            );
            sleep(TICK);
        }
    }

    fn signal(&mut self, kind: i32) {
        assert!(self.child.try_wait().unwrap().is_none());
        // SAFETY: signal only the direct child whose PID is still held.
        assert_eq!(unsafe { libc::kill(self.child.id() as i32, kind) }, 0);
    }

    fn finish(mut self, input: &str, expected: i32) -> String {
        if !input.is_empty() {
            self.child
                .stdin
                .as_mut()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
        }
        drop(self.child.stdin.take());
        let left = self.deadline.saturating_duration_since(Instant::now());
        let status = self
            .child
            .wait_timeout(left)
            .unwrap()
            .expect("application did not exit");
        let err = fs::read_to_string(&self.err).unwrap();
        assert!(
            !err.contains("Traceback"),
            "application raised an exception"
        );
        assert_eq!(status.code(), Some(expected), "{err}");
        fs::read_to_string(&self.out).unwrap()
    }
}

fn with_store<T>(home: &Home, apply: impl FnOnce(&Store<'_>, &Path) -> T) -> T {
    let root = home.path().join("records");
    let key = |create| key_for_data(&root, &home.path().join("key/backup.key"), create);
    apply(&Store::new(&root, true, &key), &root)
}
fn attempts(home: &Home) -> Vec<Value> {
    with_store(home, |store, root| {
        let text = store
            .read_text(&root.join("tutor/attempts.jsonl"), Some(""), false)
            .unwrap()
            .unwrap();
        text.lines()
            .map(|row| serde_json::from_str(row).unwrap())
            .collect()
    })
}
fn ready() -> Home {
    let home = Home::new();
    Session::cli(&home, &["init"]).finish("", 0);
    home
}

fn read_today(home: &Home, now: &str) -> (Value, String) {
    // Both reads share one native response cache. Bind a fresh loopback
    // port so parallel sessions never share a server or its clock.
    let token = "synthetic-session";
    let mut server = Session::launch_at(
        home,
        home.command(binary("web-component"))
            .env("CAREERBREW_SERVE_TOKEN", token)
            .args(["serve", "--port", "0"]),
        now,
    );
    let path = server.out.clone();
    let port = || {
        fs::read_to_string(&path)
            .unwrap()
            .split_once("http://127.0.0.1:")?
            .1
            .split_once('/')?
            .0
            .parse::<u16>()
            .ok()
    };
    server.until(|| port().is_some());
    let port = port().unwrap();
    let get = |path: &str| -> Value {
        let response = ureq::get(&format!("http://127.0.0.1:{port}{path}"))
            .timeout(LIMIT)
            .set("X-Careerbrew-Token", token)
            .call()
            .unwrap();
        assert_eq!(response.status(), 200, "{path}");
        serde_json::from_reader(response.into_reader()).unwrap()
    };
    let today = get("/api/today");
    let changes = get("/api/changes");
    server.signal(libc::SIGTERM);
    server.finish("", 0);
    (today, changes["version"].as_str().unwrap().to_owned())
}

fn owner_action(home: &Home, now: &str, args: &[&str]) {
    std::fs::write(home.path().join(".records.careerbrew-test-owner"), "").unwrap();
    Session::launch_at(
        home,
        home.command(binary("careerbrew-native"))
            .env("CAREERBREW_TEST_OWNER", "1")
            .args(args),
        now,
    )
    .finish("", 0);
}

#[test]
fn today_study_suggestion_uses_the_live_deadline() {
    let home = ready();
    let first = "2026-11-02T10:00:00-04:00";
    owner_action(
        &home,
        first,
        &[
            "goals",
            "set",
            "Review notes",
            "--date",
            "2026-11-02",
            "--minutes",
            "10",
        ],
    );
    let (before, version) = read_today(&home, first);
    assert_eq!(
        before["plan"]["schedule"][0]["end"],
        "2026-11-02T10:10-04:00"
    );
    let (after, unchanged) = read_today(&home, "2026-11-02T10:11:00-04:00");
    assert_eq!(version, unchanged);
    assert_eq!(
        after["plan"]["schedule"][0]["end"],
        "2026-11-02T10:21-04:00"
    );
    assert_eq!(after["next"]["kind"], "study");
    assert_eq!(after["next"]["task"], "goal:review");
}

#[test]
fn today_read_keeps_version() {
    let home = ready();
    let read = |now| {
        let (today, version) = read_today(&home, now);
        (today["plan"].clone(), version)
    };
    let saved = || {
        with_store(&home, |store, root| {
            let text = store
                .read_text(&root.join("day/plan-2026-11-02.json"), None, false)
                .unwrap()
                .unwrap();
            serde_json::from_str::<Value>(&text).unwrap()
        })
    };
    let first = "2026-11-02T10:00:00-04:00";
    let later = "2026-11-02T10:01:00-04:00";
    let empty = read("2026-11-02T09:59:00-04:00").1;
    assert_eq!(read(first).1, empty, "empty plan");

    owner_action(
        &home,
        first,
        &["work", "task", "Review draft", "--hours", "1"],
    );
    let (plan, version) = read(first);
    assert_ne!(version, empty);
    assert_eq!(plan["schedule"][0]["task"], "t001");
    assert_eq!(plan["schedule"][0]["start"], "2026-11-02T10:00-04:00");
    assert_eq!(plan["schedule"][0]["end"], "2026-11-02T11:00-04:00");
    let snapshot = saved();
    let (idle, unchanged) = read(later);
    assert_eq!(plan["free_minutes"], 450);
    assert_eq!(idle["free_minutes"], 449);
    assert_eq!(plan["focus_minutes"], 360);
    assert_eq!(idle["focus_minutes"], 359);
    assert_eq!(idle["schedule"][0]["start"], "2026-11-02T10:01-04:00");
    assert_eq!(idle["schedule"][0]["end"], "2026-11-02T11:01-04:00");
    assert_eq!(version, unchanged, "only the scheduled times advanced");
    assert_eq!(saved(), snapshot);

    owner_action(
        &home,
        later,
        &["work", "task-set", "t001", "--hours", "1.5"],
    );
    let (longer, resized) = read(later);
    assert_ne!(resized, unchanged);
    assert_eq!(longer["schedule"][0]["end"], "2026-11-02T11:31-04:00");
    assert_eq!(saved()["schedule"][0]["end"], longer["schedule"][0]["end"]);

    owner_action(
        &home,
        later,
        &["work", "task", "Check references", "--hours", "1"],
    );
    let (updated, changed) = read(later);
    assert_ne!(changed, resized);
    assert_eq!(updated["schedule"].as_array().unwrap().len(), 2);
    // The task file itself changes the version. Check the stored plan separately.
    let snapshot = saved();
    assert_eq!(snapshot["schedule"].as_array().unwrap().len(), 2);
    assert!(snapshot["schedule"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["task"] == "t002"));
    assert_eq!(snapshot["free_minutes"], idle["free_minutes"]);
    assert_eq!(read(later).1, changed);
}

fn drill(home: &Home, count: &str) -> Session {
    Session::cli(home, &["drill", "session", "--count", count])
}

#[test]
fn eof_during_grading_discards_the_open_item() {
    let home = ready();
    let out = drill(&home, "2").finish("\n", 0);
    assert!(out.contains("[y/N]") && out.contains("session done: 0 item(s)"));
    assert!(attempts(&home).is_empty());
}

#[test]
fn ctrl_c_while_waiting_for_input() {
    let home = ready();
    let mut session = drill(&home, "1");
    let path = session.out.clone();
    session.until(|| {
        String::from_utf8_lossy(&fs::read(&path).unwrap()).contains("press Enter to grade... ")
    });
    // Keep stdin open until exit so EOF cannot race with the interrupt.
    let _input = session.child.stdin.take().unwrap();
    session.signal(libc::SIGINT);
    let out = session.finish("", 130);
    assert!(out.contains("session stopped: 0 item(s)"));
    assert!(attempts(&home).is_empty());
}

#[test]
fn full_answer_records_one_item() {
    let home = ready();
    let out = drill(&home, "1").finish(&format!("\n{}", "y\n".repeat(20)), 0);
    assert!(out.contains("session done: 1 item(s)"));
    let saved = attempts(&home);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0]["graded_by"], "self");
    assert_eq!(saved[0]["missed"], serde_json::json!([]));
}

#[test]
fn quit_at_prompt_or_mid_grade_preserves_prior_attempt() {
    let home = ready();
    Session::cli(
        &home,
        &["drill", "answer", "beh-impact-1", "--met", "result"],
    )
    .finish("", 0);
    let prior = attempts(&home);
    assert_eq!(prior.len(), 1);
    assert_eq!(prior[0]["item"], "beh-impact-1");
    for prefix in ["", "\ny\n"] {
        let input = format!("{prefix} Q \n{}", "n\n".repeat(20));
        let out = drill(&home, "1").finish(&input, 0);
        assert!(out.contains("session stopped: 0 item(s)"));
        assert_eq!(attempts(&home), prior);
    }
}

fn priority(pid: u32) -> i32 {
    // SAFETY: read the current process (zero) or one of its direct children.
    unsafe { libc::getpriority(libc::PRIO_PROCESS, pid as _) }
}

fn watcher(start: i32) {
    let home = Home::new();
    let path = home.path().join("records/day/watch.json");
    with_store(&home, |store, _| {
        store.write_text(&path, "{\"state\":\"on\"}\n").unwrap()
    });
    // A non-root runner cannot reduce its inherited nice value. Linux caps
    // the request at 19. macOS permits 20, where even os.nice(0) can fail.
    let ceiling = if cfg!(target_os = "linux") { 19 } else { 20 };
    let inherited = priority(0);
    let initial = start.max(inherited).min(ceiling);
    let mut cmd = if initial > inherited {
        let mut nice = home.command("nice");
        nice.arg("-n")
            .arg((initial - inherited).to_string())
            .arg(binary("careerbrew-native"));
        nice
    } else {
        home.command(binary("careerbrew-native"))
    };
    let mut session = Session::launch(&home, cmd.args(["__day-watch", "--interval=60"]));
    let state = || {
        with_store(&home, |store, _| {
            let text = store.read_text(&path, None, false).unwrap().unwrap();
            serde_json::from_str::<Value>(&text).unwrap()
        })
    };
    session.until(|| state()["last_cycle"].is_object());
    let actual = priority(session.child.id());
    assert!(
        actual >= 10 && actual >= initial,
        "nice {initial} became {actual}"
    );
    session.signal(libc::SIGTERM);
    let out = session.finish("", 0);
    assert_eq!(out, "{\"exit\": \"ok\"}\n");
    assert_eq!(
        serde_json::from_str::<Value>(out.trim()).unwrap()["exit"],
        "ok"
    );
    let final_state = state();
    assert!(final_state["pid"].is_null());
    assert_eq!(final_state["cpu_history"].as_array().unwrap().len(), 1);
}

#[test]
fn watcher_starts_at_nice_ceiling() {
    watcher(20);
}
#[test]
fn watcher_lowers_scheduling_priority_if_needed() {
    watcher(3);
}
