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

fn python() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join(".venv/bin/python")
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
        let out = home.path().join("stdout");
        let err = home.path().join("stderr");
        let child = cmd
            .env("CAREERBREW_HOME", home.path().join("records"))
            .env("CAREERBREW_ENCRYPT", "on")
            .env("CAREERBREW_NATIVE", "off")
            .env("CAREERBREW_NOTIFY", "off")
            .env("CAREERBREW_NOW", "2026-11-02T09:00:00-04:00")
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
        Self::launch(
            home,
            home.command(python())
                .args(["-I", "-B", "-m", "careerbrew"])
                .args(args),
        )
    }

    fn until(&mut self, condition: impl Fn() -> bool) {
        while !condition() {
            assert!(
                self.child.try_wait().unwrap().is_none(),
                "application exited before readiness"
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
        assert_eq!(status.code(), Some(expected));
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
            .arg(python());
        nice
    } else {
        home.command(python())
    };
    let mut session = Session::launch(
        &home,
        cmd.args(["-I", "-B", "-m", "careerbrew.day.watch", "--interval=60"]),
    );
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
