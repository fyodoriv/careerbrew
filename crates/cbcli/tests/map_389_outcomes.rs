//! The cases of issue #389 that had no native
//! proof (#2088 Part A): the sent-update writers and `accept` as library
//! calls, with the native `work promise` readers. Synthetic data only.
use careerbrew_day::promises::{accept, PromiseRecorder, ProsePromises};
use careerbrew_day::{pm_learn, Result};
use careerbrew_projects::{projects, promises};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

static ENV: Mutex<()> = Mutex::new(());
const HISTORIES: &str = include_str!("../../../tests/fixtures/pm-promise-outcomes/histories.json");
const SKIPPED: &str =
    include_str!("../../../tests/fixtures/pm-promise-outcomes/skipped-workday.json");
const WAIT: Duration = Duration::from_secs(8);

struct Fx {
    _dir: tempfile::TempDir,
    root: PathBuf,
    d: Value,
    _env: MutexGuard<'static, ()>,
}

fn text(value: &Value) -> &str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("not text: {value}"))
}

fn at(clock: &str) {
    std::env::set_var("CAREERBREW_NOW", clock);
}

fn home(fixture: &str) -> Fx {
    let _env = ENV.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(".plaintext"), "").unwrap();
    let d: Value = serde_json::from_str(fixture).unwrap();
    std::env::set_var("HOME", &base);
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", base.join("backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("TZ", "America/Toronto");
    std::env::remove_var("CAREERBREW_ENCRYPT");
    at(d["clock"].as_str().unwrap_or("2026-11-03T12:00:00-04:00"));
    Fx {
        _dir: dir,
        root,
        d,
        _env,
    }
}

/// The home after the first day's update, and the one promise it made.
fn setup() -> (Fx, String) {
    let fx = home(HISTORIES);
    fx.save(
        text(&fx.d["first_day"]),
        text(&fx.d["first"]),
        Some(&fx.d["first_receipt"]),
    );
    let names: Vec<String> = fx.open().into_keys().collect();
    assert_eq!(names.len(), 1);
    (fx, names[0].clone())
}

fn save_to(
    root: &Path,
    day: &str,
    body: &str,
    receipt: Option<&Value>,
    to: &dyn PromiseRecorder,
) -> Result<()> {
    let receipt = receipt.map(|r| pm_learn::Receipt {
        channel: text(&r["channel"]),
        ts: text(&r["ts"]),
    });
    pm_learn::save_sent(root, day, body, receipt.as_ref(), to)
}

impl Fx {
    fn save(&self, day: &str, body: &str, receipt: Option<&Value>) {
        save_to(&self.root, day, body, receipt, &ProsePromises).unwrap();
    }
    /// The next day's update of one fixture case.
    fn next(&self, case: &str) {
        self.save(
            text(&self.d["next_day"]),
            text(&self.d[case]["sent"]),
            Some(&self.d["next_receipt"]),
        );
    }
    /// Open promises: name to due day.
    fn open(&self) -> BTreeMap<String, String> {
        promises::open_list(&self.root, true, false)
            .unwrap()
            .iter()
            .map(|r| (text(&r["name"]).to_owned(), text(&r["due"]).to_owned()))
            .collect()
    }
    fn run(&self, args: &[&str]) -> (i32, String) {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
        cmd.env_clear()
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .env("PATH", "/usr/bin:/bin")
            .env("CAREERBREW_MODEL_SERVERS", "");
        let keys = "HOME CAREERBREW_HOME CAREERBREW_KEY_FILE CAREERBREW_EVENTS CAREERBREW_NOW TZ";
        for key in keys.split(' ') {
            cmd.env(key, std::env::var_os(key).unwrap());
        }
        let done = cmd.args(args).output().unwrap();
        assert!(done.stderr.is_empty(), "{args:?}: {done:?}");
        (
            done.status.code().unwrap(),
            String::from_utf8(done.stdout).unwrap(),
        )
    }
    fn outcomes(&self) -> Vec<Value> {
        let (code, out) = self.run(&["work", "promise", "outcomes", "--json"]);
        assert_eq!(code, 0, "{out}");
        assert!(!out.contains("Ship the sample") && !out.contains("C389FIXTURE"));
        let value: Value = serde_json::from_str(&out).unwrap();
        value["outcomes"].as_array().unwrap().clone()
    }
    fn row(&self, name: &str) -> Value {
        let mut rows = self.outcomes();
        rows.retain(|row| row["promise"] == name);
        assert_eq!(rows.len(), 1, "{rows:?}");
        rows.remove(0)
    }
    fn id(&self, name: &str) -> String {
        text(&self.row(name)["id"]).to_owned()
    }
    fn record(&self, name: &str) -> Value {
        projects::load(&self.root).unwrap()[name].clone()
    }
    fn stats(&self) -> Value {
        let (code, out) = self.run(&["work", "promise", "stats", "--days", "7", "--json"]);
        assert_eq!(code, 0, "{out}");
        assert!(!out.contains("canary"), "{out}");
        serde_json::from_str(&out).unwrap()
    }
    fn file(&self) -> Vec<u8> {
        std::fs::read(self.root.join("work/projects.yaml")).unwrap()
    }
}

#[test]
fn the_web_accept_form_needs_one_confirmation() {
    let (fx, original) = setup();
    std::env::set_var(
        "CAREERBREW_NATIVE_BIN",
        env!("CARGO_BIN_EXE_careerbrew-native"),
    );
    let (status, why) = careerbrew_web::actions_run::post(
        "/api/actions/work.promise.accept",
        &json!({"values": {"proposal_id": "synthetic"}}),
    )
    .expect("served natively")
    .map(|_| ())
    .unwrap_err();
    assert_eq!(status, 400, "{why}");
    assert!(why.ends_with(": confirm to run it"), "{why}");

    // A confirmed post runs, and a stale or used proposal is refused.
    fx.next("O01");
    let old = fx.id(&original);
    fx.next("O02");
    let moved = fx.id(&original);
    // Made far in the future: the owner proof is judged by the wall clock.
    let token = json!({"token": "synthetic-stored-token-0123456789", "created": "2126-01-01T00:00:00+00:00"});
    std::fs::write(fx.root.join("day/web-token.json"), token.to_string()).unwrap();
    let decide = |id: &str| {
        let answer = careerbrew_web::actions_run::post(
            "/api/actions/work.promise.accept",
            &json!({"values": {"proposal_id": id}, "confirm": true}),
        )
        .expect("served natively")
        .expect("ran");
        let body: Value = serde_json::from_str(&careerbrew_web::json::dumps(&answer)).unwrap();
        body["exit"].clone()
    };
    let before = fx.file();
    assert_eq!(decide(&old), 2, "a stale proposal");
    assert_eq!(fx.file(), before);
    assert_eq!(decide(&moved), 0);
    let kept = fx.file();
    assert_eq!(decide(&moved), 2, "a proposal applies once");
    assert_eq!(fx.file(), kept);
}

/// `accept` refused because the proposal is no longer the current one.
fn stale(root: &Path, id: &str) {
    let error = accept(root, id).unwrap_err();
    assert_eq!(error.message, "PM promise proposal is no longer current");
}

#[test]
fn a_replayed_update_keeps_the_moved_promise_identity() {
    let (fx, original) = setup();
    fx.next("O02");
    let first = fx.open();
    fx.next("O02");
    assert_eq!(fx.open(), first);
    assert_eq!(first.into_keys().collect::<Vec<_>>(), [original]);
}

/// A promise writer that stops the save, as a lost process would.
struct Interrupted;

impl PromiseRecorder for Interrupted {
    fn record(&self, _root: &Path, _day: &str, _value: &str, _revision: &str) -> Result<()> {
        Err(std::io::Error::other("synthetic interruption").into())
    }
}

#[test]
fn an_interrupted_sent_save_retires_the_old_proposal() {
    let (fx, original) = setup();
    fx.next("O01");
    let old = fx.id(&original);
    let day = text(&fx.d["next_day"]).to_owned();
    // Stopped after the text, the receipt and the revision, before the promises.
    let stopped = save_to(
        &fx.root,
        &day,
        text(&fx.d["O02"]["sent"]),
        Some(&fx.d["next_receipt"]),
        &Interrupted,
    );
    assert!(stopped.is_err());
    assert!(fx.outcomes().iter().all(|row| row["id"] != old.as_str()));
    stale(&fx.root, &old);
    assert!(fx.record(&original)["promise"].get("closed").is_none());
    fx.next("O02");
    assert_eq!(fx.row(&original)["state"], "moved");

    // The files a save leaves when it stops at the receipt or at the
    // revision: the new text, the receipt and no revision.
    fx.next("O01");
    let before_stop = fx.id(&original);
    let sent = fx.root.join(pm_learn::sent_relative(&day));
    std::fs::write(sent, format!("{}\n", text(&fx.d["O02"]["sent"]).trim())).unwrap();
    std::fs::remove_file(fx.root.join(pm_learn::outcome_relative(&day))).unwrap();
    assert!(fx
        .outcomes()
        .iter()
        .all(|row| row["id"] != before_stop.as_str()));
    stale(&fx.root, &before_stop);
    fx.next("O02");

    // Stopped earlier: a save removes the revision before it writes anything.
    let moved = fx.id(&original);
    std::fs::remove_file(fx.root.join(pm_learn::outcome_relative(&day))).unwrap();
    assert!(accept(&fx.root, &moved).is_err());
    assert!(fx.record(&original)["promise"].get("closed").is_none());
}

#[test]
fn a_corrected_source_puts_an_accepted_decision_up_for_review() {
    for (case, corrected) in [("O01", "O03"), ("O02", "O01")] {
        let (fx, original) = setup();
        fx.next(case);
        accept(&fx.root, &fx.id(&original)).unwrap();
        let accepted = fx.record(&original);
        fx.next(corrected);
        let warning = fx.row(&original);
        assert_eq!(warning["state"], "decision-needs-review", "{case}");
        assert_eq!(warning["id"], "", "{case}");
        let after = fx.record(&original);
        assert_eq!(after.get("archived_at"), accepted.get("archived_at"));
        assert_eq!(after["promise"]["due"], accepted["promise"]["due"]);
        assert_eq!(
            after["promise"]["pm_decision"],
            accepted["promise"]["pm_decision"]
        );
        let counts = fx.stats();
        for key in ["kept_on_time", "kept_late", "moved"] {
            assert_eq!(counts[key], 0, "{case} {key}: {counts}");
        }
    }
}

/// Holds a save inside its promise write until the test lets it go.
struct Gate {
    entered: Sender<()>,
    release: Mutex<Receiver<()>>,
}

impl PromiseRecorder for Gate {
    fn record(&self, root: &Path, day: &str, value: &str, revision: &str) -> Result<()> {
        self.entered.send(()).unwrap();
        self.release.lock().unwrap().recv_timeout(WAIT).unwrap();
        ProsePromises.record(root, day, value, revision)
    }
}

#[test]
fn accept_waits_for_a_running_sent_save_and_refuses_the_stale_id() {
    let (fx, original) = setup();
    fx.next("O01");
    let old = fx.id(&original);
    let (entered, seen) = channel();
    let (release, held) = channel();
    let gate = Arc::new(Gate {
        entered,
        release: Mutex::new(held),
    });
    let (root, data) = (fx.root.clone(), fx.d.clone());
    let writing = std::thread::spawn(move || {
        save_to(
            &root,
            text(&data["next_day"]),
            text(&data["O02"]["sent"]),
            Some(&data["next_receipt"]),
            &*gate,
        )
        .unwrap();
    });
    seen.recv_timeout(WAIT).unwrap();
    let root = fx.root.clone();
    let deciding = std::thread::spawn(move || accept(&root, &old).is_err());
    std::thread::sleep(Duration::from_millis(100));
    let early = deciding.is_finished();
    release.send(()).unwrap();
    writing.join().unwrap();
    assert!(!early, "accept ran while the update was being saved");
    assert!(deciding.join().unwrap(), "a stale proposal was accepted");
    assert!(fx.record(&original)["promise"].get("closed").is_none());
}

#[test]
fn accept_takes_the_feed_lock_so_no_message_changes_under_it() {
    let (fx, original) = setup();
    fx.next("O01");
    let proposal = fx.id(&original);
    let lock = careerbrew_feed::feed::feed_dir(&fx.root).join(".lock");
    let held = careerbrew_vault::lock::acquire_exact(&lock).unwrap();
    let root = fx.root.clone();
    let deciding = std::thread::spawn(move || accept(&root, &proposal).map(|()| true).unwrap());
    std::thread::sleep(Duration::from_millis(200));
    let early = deciding.is_finished();
    drop(held);
    assert!(deciding.join().unwrap());
    assert!(!early, "accept did not wait for the feed writer");
}

#[test]
fn accept_holds_the_feed_lock_while_it_decides() {
    let (fx, original) = setup();
    fx.next("O01");
    let proposal = fx.id(&original);
    let (entered, seen) = channel();
    let (release, held) = channel();
    let root = fx.root.clone();
    let projects_held = std::thread::spawn(move || {
        projects::with_lock(&root, || {
            entered.send(()).unwrap();
            held.recv_timeout(WAIT).unwrap();
            Ok(())
        })
        .unwrap();
    });
    seen.recv_timeout(WAIT).unwrap();
    let root = fx.root.clone();
    let deciding = std::thread::spawn(move || accept(&root, &proposal).map(|()| true).unwrap());
    std::thread::sleep(Duration::from_millis(300));
    let early = deciding.is_finished();
    let receipt = &fx.d["next_receipt"];
    let id = format!(
        "slack:{}:{}",
        text(&receipt["channel"]),
        text(&receipt["ts"])
    );
    let replacement = json!({
        "id": id, "source": "slack", "kind": "message", "at": "2026-11-02T17:00:00Z",
        "title": "Synthetic update", "actor": "me", "channel": "example",
        "text": fx.d["O02"]["sent"]
    });
    let root = fx.root.clone();
    let (started, writing) = channel();
    let (got, wrote) = channel();
    let writer = std::thread::spawn(move || {
        started.send(()).unwrap();
        careerbrew_feed::feed::ingest(
            &root,
            &[replacement],
            "user",
            "feed",
            &[],
            &careerbrew_live::live::Provider,
        )
        .unwrap();
        got.send(()).unwrap();
    });
    writing.recv_timeout(WAIT).unwrap();
    let free = wrote.recv_timeout(Duration::from_millis(300)).is_ok();
    let published = careerbrew_feed::feed::originals(&fx.root)
        .unwrap()
        .contains_key(&id);
    release.send(()).unwrap();
    projects_held.join().unwrap();
    assert!(deciding.join().unwrap());
    writer.join().unwrap();
    assert!(!early, "accept decided without the projects lock");
    assert!(
        !free && !published,
        "a feed writer ran while accept was deciding"
    );
    let sent = pm_learn::pm_sent_text(&fx.root, text(&fx.d["next_day"])).unwrap();
    assert_eq!(sent.as_deref(), Some(text(&fx.d["O02"]["sent"])));
}

#[test]
fn replaying_an_older_day_never_replaces_a_newer_observation() {
    let (fx, original) = setup();
    fx.next("O01");
    let later_receipt = json!({"channel": "C389FIXTURE", "ts": "1793725200.000004"});
    fx.save(
        "2026-11-03",
        text(&fx.d["O02"]["sent"]),
        Some(&later_receipt),
    );
    let before = fx.row(&original);
    assert_eq!(before["state"], "moved");
    fx.next("O01");
    assert_eq!(fx.row(&original), before);
    accept(&fx.root, text(&before["id"])).unwrap();
    let accepted = fx.record(&original)["promise"].clone();
    fx.next("O01");
    assert_eq!(fx.record(&original)["promise"], accepted);
    assert!(fx
        .outcomes()
        .iter()
        .all(|r| r["promise"] != original.as_str()));
}

#[test]
fn the_owner_accepts_the_exact_revision_once_and_a_manual_drop_stays_apart() {
    let (fx, original) = setup();
    fx.next("O01");
    let old = fx.id(&original);
    fx.next("O02");
    let moved = fx.row(&original);
    assert_eq!(moved["state"], "moved");
    let id = text(&moved["id"]).to_owned();
    assert_ne!(id, old);
    let before = fx.file();
    let (code, out) = fx.run(&["work", "promise", "accept", &id, "--yes"]);
    assert_eq!(code, 2, "a piped accept is refused: {out}");
    assert_eq!(fx.file(), before);
    assert!(accept(&fx.root, &old).is_err());
    assert_eq!(fx.file(), before);
    accept(&fx.root, &id).unwrap();
    let kept = fx.file();
    assert!(accept(&fx.root, &id).is_err(), "a proposal applies once");
    assert_eq!(fx.file(), kept);
    let current = fx.record(&original)["promise"].clone();
    assert_eq!(current["due"], "2026-11-03");
    assert_eq!(current["original_due"], "2026-11-02");
    assert!(current.get("closed").is_none());
    let name = promises::add(&fx.root, "Synthetic manual drop", "", "2026-11-04", "", "").unwrap();
    promises::close(&fx.root, &name, "dropped").unwrap();
    assert_eq!(fx.record(&name)["promise"]["closed"], "dropped");
}

#[test]
fn stats_count_only_the_window_and_give_the_median_days_to_keep() {
    for (case, rows, expected) in [
        (
            "boundary",
            &[
                (
                    "Synthetic outside canary",
                    "2026-10-27",
                    "2026-10-28",
                    "2026-10-28",
                ),
                (
                    "Synthetic inside canary",
                    "2026-10-28",
                    "2026-10-29",
                    "2026-10-29",
                ),
            ][..],
            (1, 1, 0, json!(1)),
        ),
        ("empty", &[][..], (0, 0, 0, Value::Null)),
        (
            "median",
            &[
                (
                    "Synthetic on-time canary",
                    "2026-10-28",
                    "2026-10-29",
                    "2026-10-29",
                ),
                (
                    "Synthetic late canary",
                    "2026-10-29",
                    "2026-10-30",
                    "2026-11-01",
                ),
            ][..],
            (2, 1, 1, json!(2)),
        ),
    ] {
        let fx = home("{}");
        for (title, made, due, closed) in rows {
            at(&format!("{made}T12:00:00-04:00"));
            let name = promises::add(&fx.root, title, "", due, "", "").unwrap();
            at(&format!("{closed}T12:00:00-04:00"));
            promises::close(&fx.root, &name, "done").unwrap();
        }
        at("2026-11-03T12:00:00-04:00");
        let (made, on_time, late, median) = expected;
        let got = fx.stats();
        let want = json!({"made": made, "kept_on_time": on_time, "kept_late": late, "moved": 0, "dropped": 0, "not_mentioned": 0, "median_days_to_keep": median});
        let got_number = got["median_days_to_keep"].as_f64();
        assert_eq!(
            got_number,
            want["median_days_to_keep"].as_f64(),
            "{case}: {got}"
        );
        let mut whole = got.clone();
        whole["median_days_to_keep"] = want["median_days_to_keep"].clone();
        assert_eq!(whole, want, "{case}: {got}");
    }
}

/// An update on Friday, none on Monday, then the next one on Tuesday.
fn skipped() -> (Fx, String) {
    let fx = home(SKIPPED);
    at(text(&fx.d["first_clock"]));
    fx.save(
        text(&fx.d["first_day"]),
        text(&fx.d["first_sent"]),
        Some(&fx.d["first_receipt"]),
    );
    let open = fx.open();
    assert_eq!(open.len(), 1);
    let (name, due) = open.into_iter().next().unwrap();
    assert_eq!(due, text(&fx.d["missed_day"]));
    let missed = text(&fx.d["missed_day"]);
    assert!(pm_learn::pm_sent_text(&fx.root, missed).unwrap().is_none());
    assert!(!fx.root.join(pm_learn::receipt_relative(missed)).exists());
    at(text(&fx.d["next_clock"]));
    (fx, name)
}

#[test]
fn an_update_after_a_skipped_workday_moves_the_same_promise() {
    let (fx, original) = skipped();
    let mut seen = Vec::new();
    for _ in 0..2 {
        fx.save(
            text(&fx.d["next_day"]),
            text(&fx.d["repeated_sent"]),
            Some(&fx.d["next_receipt"]),
        );
        seen.push((fx.open(), fx.outcomes()));
    }
    assert_eq!(seen[0], seen[1]);
    let (open, outcomes) = &seen[1];
    let missed = text(&fx.d["missed_day"]).to_owned();
    let new_due = text(&fx.d["new_due"]).to_owned();
    assert_eq!(*open, BTreeMap::from([(original.clone(), missed.clone())]));
    assert_eq!(outcomes.len(), 1, "{outcomes:?}");
    assert_eq!(outcomes[0]["promise"], original.as_str());
    assert_eq!(outcomes[0]["state"], "moved");
    assert_eq!(outcomes[0]["due"], new_due.as_str());
    accept(&fx.root, text(&outcomes[0]["id"])).unwrap();
    assert_eq!(
        fx.open(),
        BTreeMap::from([(original.clone(), new_due.clone())])
    );
    let saved = fx.record(&original)["promise"].clone();
    assert_eq!(saved["due"], new_due.as_str());
    assert_eq!(saved["original_due"], missed.as_str());
    assert!(saved.get("closed").is_none());
}

#[test]
fn an_unclear_update_after_a_skipped_workday_changes_no_old_promise() {
    for case in ["unrelated", "ambiguous", "no-receipt"] {
        let (fx, _) = skipped();
        if case == "ambiguous" {
            // A second prior identity through the manual sent writer.
            fx.save(text(&fx.d["older_day"]), text(&fx.d["older_sent"]), None);
        }
        let before = fx.open();
        assert_eq!(
            before.len(),
            if case == "ambiguous" { 2 } else { 1 },
            "{case}"
        );
        let records = projects::load(&fx.root).unwrap();
        let identities: std::collections::BTreeSet<_> = before
            .keys()
            .map(|name| text(&records[name]["promise"]["identity_digest"]))
            .collect();
        assert_eq!(identities.len(), 1, "{case}");
        assert!(!identities.contains(""), "{case}");
        let body = if case == "unrelated" {
            "unrelated_sent"
        } else {
            "repeated_sent"
        };
        let receipt = (case != "no-receipt").then(|| &fx.d["next_receipt"]);
        fx.save(text(&fx.d["next_day"]), text(&fx.d[body]), receipt);
        let after = fx.open();
        for (name, due) in &before {
            assert_eq!(after.get(name), Some(due), "{case}");
            let promise = fx.record(name)["promise"].clone();
            assert!(promise.get("closed").is_none(), "{case}");
            assert!(promise.get("pm_decision").is_none(), "{case}");
        }
        let new: Vec<_> = after.keys().filter(|k| !before.contains_key(*k)).collect();
        for name in &new {
            assert_eq!(after[*name], text(&fx.d["new_due"]), "{case}");
        }
        let outcomes = fx.outcomes();
        assert!(
            outcomes.iter().all(|row| row["id"] == ""),
            "{case}: {outcomes:?}"
        );
        let states: Vec<&str> = outcomes.iter().map(|row| text(&row["state"])).collect();
        if case == "ambiguous" {
            assert!(new.len() <= 1, "{case}");
            assert!(states.iter().all(|s| *s == "ambiguous"), "{states:?}");
        } else {
            assert_eq!(new.len(), 1, "{case}");
            let allowed = if case == "unrelated" {
                "not-mentioned"
            } else {
                ""
            };
            assert!(states.iter().all(|s| *s == allowed), "{case}: {states:?}");
        }
    }
}

/// The child of the next test: a save whose text is over the file size limit.
/// Without `CB389_ROOT` it does nothing.
#[test]
fn child_save_under_a_size_limit() {
    let Some(root) = std::env::var_os("CB389_ROOT") else {
        return;
    };
    let d: Value = serde_json::from_str(HISTORIES).unwrap();
    let mut body = text(&d["O02"]["sent"]).to_owned();
    if let Ok(size) = std::env::var("CB389_REVISION_LIMIT") {
        // The replacement text fits. The larger revision cannot be written.
        let size = size.parse().unwrap();
        let limit = libc::rlimit {
            rlim_cur: size,
            rlim_max: size,
        };
        // SAFETY: this child runs only this case. The limit lives through the call.
        unsafe {
            assert_ne!(libc::signal(libc::SIGXFSZ, libc::SIG_IGN), libc::SIG_ERR);
            assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &limit), 0);
        }
    } else {
        body.push_str(&"x".repeat(20_000));
    }
    let day = text(&d["next_day"]);
    let receipt = Some(&d["next_receipt"]);
    save_to(Path::new(&root), day, &body, receipt, &ProsePromises).unwrap();
}

#[test]
fn a_failed_write_of_the_sent_text_retires_the_old_proposal() {
    let (fx, original) = setup();
    fx.next("O01");
    let old = fx.id(&original);
    let day = text(&fx.d["next_day"]).to_owned();
    let sent = fx.root.join(pm_learn::sent_relative(&day));
    let before = std::fs::read(&sent).unwrap();
    // `ulimit -f` counts blocks of 512 or 1024 bytes: the long text does not
    // fit, and the small files before it do.
    let limited = r#"trap '' XFSZ; ulimit -c 0; ulimit -f 16; exec "$0" --exact child_save_under_a_size_limit"#;
    let done = std::process::Command::new("/bin/sh")
        .args(["-c", limited])
        .arg(std::env::current_exe().unwrap())
        .env("CB389_ROOT", &fx.root)
        .output()
        .unwrap();
    // The signal is ignored, so the write returns an error to the save and
    // the child fails as a test does (101), not by a signal. The store's
    // error names no system error.
    let said = String::from_utf8_lossy(&done.stdout);
    assert_eq!(done.status.code(), Some(101), "{done:?}");
    assert!(said.contains("feed storage operation failed"), "{said}");
    assert_eq!(std::fs::read(&sent).unwrap(), before);
    assert!(fx.outcomes().iter().all(|row| row["id"] != old.as_str()));
    stale(&fx.root, &old);
    assert!(fx.record(&original)["promise"].get("closed").is_none());
    fx.next("O02");
    assert_eq!(fx.row(&original)["state"], "moved");
}

/// The old proposal is gone, and a later save applies the update.
fn retired(fx: &Fx, original: &str, old: &str) {
    assert!(fx.outcomes().iter().all(|row| row["id"] != old));
    stale(&fx.root, old);
    assert!(fx.record(original)["promise"].get("closed").is_none());
    fx.next("O02");
    assert_eq!(fx.row(original)["state"], "moved");
}

/// A folder stands where the file goes, so the write of it fails.
fn block(path: &Path) {
    std::fs::remove_file(path).unwrap();
    std::fs::create_dir(path).unwrap();
}

#[test]
fn a_failed_write_of_the_receipt_retires_the_old_proposal() {
    let (fx, original) = setup();
    fx.next("O01");
    let old = fx.id(&original);
    let day = text(&fx.d["next_day"]).to_owned();
    let receipt = fx.root.join(pm_learn::receipt_relative(&day));
    let before = std::fs::read(&receipt).unwrap();
    block(&receipt);
    let body = text(&fx.d["O02"]["sent"]);
    let next = Some(&fx.d["next_receipt"]);
    assert!(save_to(&fx.root, &day, body, next, &ProsePromises).is_err());
    // The save removed the old revision before the write that failed.
    let revision = fx.root.join(pm_learn::outcome_relative(&day));
    assert!(!revision.exists());
    std::fs::remove_dir(&receipt).unwrap();
    std::fs::write(&receipt, before).unwrap();
    retired(&fx, &original, &old);
}

#[test]
fn a_failed_write_of_the_revision_retires_the_old_proposal() {
    let (fx, original) = setup();
    fx.next("O01");
    let old = fx.id(&original);
    let day = text(&fx.d["next_day"]).to_owned();
    let revision = fx.root.join(pm_learn::outcome_relative(&day));
    // Both revisions contain a fixed-width digest and a fixed-width token.
    let limit = revision.metadata().unwrap().len() - 1;
    let receipt = fx.root.join(pm_learn::receipt_relative(&day));
    let before = std::fs::read(&receipt).unwrap();
    assert!(before.len() as u64 <= limit);
    assert!((text(&fx.d["O02"]["sent"]).len() as u64) < limit);
    let done = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_save_under_a_size_limit"])
        .env("CB389_ROOT", &fx.root)
        .env("CB389_REVISION_LIMIT", limit.to_string())
        .output()
        .unwrap();
    assert_eq!(done.status.code(), Some(101), "{done:?}");
    assert!(
        String::from_utf8_lossy(&done.stdout).contains("feed storage operation failed"),
        "{done:?}"
    );
    let sent = std::fs::read_to_string(fx.root.join(pm_learn::sent_relative(&day))).unwrap();
    assert_eq!(sent.trim(), text(&fx.d["O02"]["sent"]));
    assert_eq!(std::fs::read(receipt).unwrap(), before);
    assert!(!revision.exists());
    retired(&fx, &original, &old);
}
