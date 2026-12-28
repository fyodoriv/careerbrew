// Named exception to clippy.toml: these stamps are not saved career data (#2095).
#![allow(clippy::disallowed_methods)]
//! Real-clock browser fixture. One invocation owns the scratch root and
//! runs the application CLI in an isolated environment for every command.
use careerbrew_vault::{store::Store, synthetic::key_for_data};
use careerbrew_xtask::native_program::{check, RELEASE};
use chrono::{DateTime, SecondsFormat, Timelike, Utc};
use serde_json::json;
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Write},
    os::unix::fs::DirBuilderExt,
    path::Path,
    process::{Child, Command, ExitCode, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use wait_timeout::ChildExt;

// Process lifetime only. Signal handlers never perform I/O or touch a child.
static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}
const POLL: Duration = Duration::from_millis(50);

fn timezone(instant: DateTime<Utc>) -> String {
    // The Etc/GMT sign is west-positive. Keep the instant and move noon.
    let west = instant.hour() as i32 - 12;
    if west == 0 {
        "Etc/GMT".into()
    } else {
        format!("Etc/GMT{west:+}")
    }
}

fn app(root: &Path) -> Command {
    let mut cmd = Command::new(RELEASE);
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LANG", "C")
        .env("LC_ALL", "C")
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOTIFY", "off")
        .env("CAREERBREW_POSTHOG_KEY", "")
        .env("CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:9")
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    for (key, name) in [
        ("HOME", "client"),
        ("CAREERBREW_HOME", "records"),
        ("CAREERBREW_KEY_FILE", "key"),
        ("CAREERBREW_PAIR_KEY_FILE", "pair"),
        ("CAREERBREW_BACKUP_DIRS", "backups"),
        ("CAREERBREW_CLAUDE_CONFIG", "no-claude.json"),
        ("CAREERBREW_CODEX_CONFIG", "no-codex.toml"),
        ("CAREERBREW_COMMANDS_DIR", "commands"),
        ("XDG_STATE_HOME", "state"),
    ] {
        cmd.env(key, root.join(name));
    }
    cmd
}

fn seed_records(root: &Path, now: DateTime<Utc>) -> io::Result<()> {
    // Mirror the normalized standup row without generating a standup report.
    let records = root.join("records");
    let key = |create| key_for_data(&records, &root.join("key"), create);
    let store = Store::new(&records, true, &key);
    let saved = (now - chrono::Duration::minutes(61)).to_rfc3339_opts(SecondsFormat::Secs, false);
    let standup = json!({
        "rows":[{"title":"Synthetic incident","owner":"me","aliases":["incident"],
                 "mine":false,"project":"","keys":[],"repos":[],"status":"","url":""}],
        "groups":[],"ticket_projects":[],"saved_at":saved
    });
    store
        .write_text(&records.join("work/standup.json"), &format!("{standup}\n"))
        .map_err(|_| io::Error::other("cannot save synthetic standup"))?;
    for (name, id, title) in [
        (
            "initial",
            "health-first",
            "Resolved first synthetic incident",
        ),
        (
            "update",
            "health-second",
            "Resolved second synthetic incident",
        ),
    ] {
        let item = json!({"id":id,"source":"pagerduty","kind":"pagerduty",
            "at":now.to_rfc3339_opts(SecondsFormat::Micros,false),"title":title,"actor":"me","status":"resolved"});
        writeln!(
            File::create_new(root.join(format!("{name}.jsonl")))?,
            "{item}"
        )?;
    }
    Ok(())
}

struct Owned(Child);
impl Drop for Owned {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn setting(root: &Path, args: &[&str], deadline: Instant) -> io::Result<()> {
    let mut child = Owned(app(root).args(args).spawn()?);
    while !STOP.load(Ordering::Relaxed) && Instant::now() < deadline {
        if let Some(status) = child.0.wait_timeout(POLL)? {
            return if status.success() {
                Ok(())
            } else {
                Err(io::Error::other("fixture setup failed"))
            };
        }
    }
    Err(io::Error::other("fixture setup interrupted or timed out"))
}

fn bound_port(line: &str) -> Option<u16> {
    let rest = line.strip_prefix("careerbrew web app: http://127.0.0.1:")?;
    let (port, _) = rest.split_once('/')?;
    port.parse().ok().filter(|&p| p != 0)
}

fn serve(root: &Path, deadline: Instant) -> io::Result<()> {
    let mut child = Owned(
        app(root)
            .args(["serve", "--port", "0"])
            .env("CAREERBREW_SERVE_TOKEN", "e2e-token-not-secret")
            .stdout(Stdio::piped())
            .spawn()?,
    );
    let stdout = child.0.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut sent = false;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if !sent {
                if let Some(port) = bound_port(&line) {
                    if tx.send(port).is_err() {
                        break;
                    }
                    sent = true;
                }
            }
        }
    });
    let mut ready = false;
    while !STOP.load(Ordering::Relaxed) {
        if child.0.try_wait()?.is_some() {
            return Err(io::Error::other("application server exited early"));
        }
        if ready {
            thread::sleep(POLL);
            continue;
        }
        if Instant::now() >= deadline {
            return Err(io::Error::other("application did not bind"));
        }
        match rx.recv_timeout(POLL) {
            Ok(port) => {
                writeln!(
                    io::stdout().lock(),
                    "careerbrew live health fixture: http://127.0.0.1:{port}/ root={}",
                    root.display()
                )?;
                ready = true;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other("server closed its output"))
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    // Playwright can interrupt the whole group. Allow that signal to finish
    // first, then forward a direct request only to the unreaped server.
    if child.0.wait_timeout(Duration::from_millis(150))?.is_none() {
        // SAFETY: this command still owns the child and has not reaped it.
        unsafe {
            libc::kill(child.0.id() as i32, libc::SIGINT);
        }
        if child.0.wait_timeout(Duration::from_millis(1500))?.is_none() {
            return Err(io::Error::other("server did not stop on interrupt"));
        }
    }
    Ok(())
}

fn fixture() -> io::Result<()> {
    check(Path::new("."), Path::new(RELEASE)).map_err(io::Error::other)?;
    for signal in [libc::SIGINT, libc::SIGTERM] {
        // SAFETY: install a process-lifetime handler before spawning any threads.
        if unsafe { libc::signal(signal, stop as *const () as libc::sighandler_t) } == libc::SIG_ERR
        {
            return Err(io::Error::last_os_error());
        }
    }
    let scratch = tempfile::Builder::new()
        .prefix("careerbrew-health-browser-")
        .tempdir()?;
    let root = scratch.path().canonicalize()?;
    fs::DirBuilder::new()
        .mode(0o700)
        .create(root.join("client"))?;
    careerbrew_vault::test_home::marked(root.join("records"));
    let deadline = Instant::now() + Duration::from_secs(160);
    setting(&root, &["init"], deadline)?;
    for (name, value) in [
        ("live_source_max_age_minutes", "1"),
        ("feed_tool_sources", "mcp__pages__*=pagerduty"),
        // The fixture runs at local noon. Before work starts, a late Today
        // read cannot shrink the saved plan by a minute during expiry.
        ("work_start", "14:00"),
    ] {
        setting(&root, &["config", "set", name, value], deadline)?;
    }
    let now = Utc::now();
    setting(
        &root,
        &["config", "set", "timezone", &timezone(now)],
        deadline,
    )?;
    seed_records(&root, now)?;
    let result = serve(&root, deadline);
    scratch.close()?;
    result
}

fn main() -> ExitCode {
    match fixture() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("live health fixture: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use chrono_tz::Tz;
    use serde_json::Value;

    #[test]
    fn every_utc_hour_lands_at_noon_without_changing_the_instant() {
        for hour in 0..24 {
            let instant = Utc.with_ymd_and_hms(2026, 11, 8, hour, 59, 59).unwrap();
            let zone: Tz = timezone(instant).parse().unwrap();
            let local = instant.with_timezone(&zone);
            assert_eq!(local.hour(), 12);
            assert_eq!(local.with_timezone(&Utc), instant);
            assert_eq!(
                (local + chrono::Duration::minutes(2)).date_naive(),
                local.date_naive()
            );
        }
    }

    #[test]
    fn refresh_after_host_midnight_keeps_both_incidents_on_today() {
        let now = Utc.with_ymd_and_hms(2026, 11, 8, 4, 54, 54).unwrap();
        let zone: Tz = timezone(now).parse().unwrap();
        let later = now + chrono::Duration::minutes(7);
        let original: Tz = "Etc/GMT+5".parse().unwrap();
        assert_ne!(
            now.with_timezone(&original).date_naive(),
            later.with_timezone(&original).date_naive()
        );
        let root = tempfile::tempdir().unwrap();
        seed_records(root.path(), now).unwrap();
        for (file, id) in [("initial", "health-first"), ("update", "health-second")] {
            let body = fs::read_to_string(root.path().join(format!("{file}.jsonl"))).unwrap();
            let item: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(item["id"], id);
            let event = DateTime::parse_from_rfc3339(item["at"].as_str().unwrap()).unwrap();
            assert_eq!(event, now);
            assert_eq!(
                event.with_timezone(&zone).date_naive(),
                later.with_timezone(&zone).date_naive()
            );
        }
        let records = root.path().join("records");
        let key = |create| key_for_data(&records, &root.path().join("key"), create);
        let store = Store::new(&records, true, &key);
        let body = store
            .read_text(&records.join("work/standup.json"), None, false)
            .unwrap()
            .unwrap();
        let record: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(record["rows"][0]["aliases"], json!(["incident"]));
        assert_eq!(record["saved_at"], "2026-11-08T03:53:54+00:00");
    }

    #[test]
    fn readiness_requires_a_bound_loopback_address() {
        assert_eq!(
            bound_port("careerbrew web app: http://127.0.0.1:8799/ (local)"),
            Some(8799)
        );
        for line in [
            "http://127.0.0.1:8799/",
            "careerbrew web app: http://127.0.0.1:0/",
            "careerbrew web app: http://0.0.0.0:8799/",
        ] {
            assert_eq!(bound_port(line), None);
        }
    }
}
