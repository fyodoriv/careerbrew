//! Direct native controls for rust-17's synthetic component boundary.

use careerbrew_day::promises::{bullets, PromiseRecorder, ProsePromises};
use careerbrew_day::{difflib, handoff, pm_learn, results, Result};
use serde_json::json;
use std::cell::RefCell;
use std::path::Path;
use std::sync::Mutex;

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn setup(root: &Path) -> std::path::PathBuf {
    std::fs::create_dir_all(root.join("home")).unwrap();
    std::env::set_var("HOME", root.join("home"));
    std::env::set_var("CAREERBREW_HOME", root.join("data"));
    std::env::set_var("CAREERBREW_KEY_FILE", root.join("keys/backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_ENCRYPT", "on");
    std::env::set_var("CAREERBREW_NOW", "2026-11-02T09:00:00+00:00");
    std::env::set_var("TZ", "UTC");
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    data
}

/// Records each call and whether the sent-day lock was held at that time.
/// The probe is a non-blocking try-lock, so it can never wait on the lock.
struct Probe {
    calls: RefCell<Vec<(String, bool)>>,
}

impl PromiseRecorder for Probe {
    fn record(&self, root: &Path, day: &str, _text: &str, revision: &str) -> Result<()> {
        let lock = root.join(format!("day/.pm-sent-{day}.lock"));
        let file = std::fs::File::open(&lock).unwrap();
        let held = matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock));
        self.calls.borrow_mut().push((revision.to_owned(), held));
        Ok(())
    }
}

#[test]
fn difflib_matches_python_reference_values() {
    assert_eq!(difflib::ratio("", ""), 1.0);
    assert_eq!(difflib::ratio("abc", ""), 0.0);
    assert_eq!(difflib::ratio("abcd", "bcda"), 0.75);
    let blocks = difflib::blocks("abxcd", "abcd");
    let found = blocks
        .iter()
        .map(|m| (m.a, m.b, m.size))
        .collect::<Vec<_>>();
    assert_eq!(found, vec![(0, 0, 2), (3, 2, 2), (5, 4, 0)]);
    let a = ["a", "b"].map(String::from);
    let b = ["a", "c"].map(String::from);
    let ops = difflib::line_opcodes(&a, &b);
    assert_eq!(
        ops.iter().map(|op| op.tag).collect::<Vec<_>>(),
        ["equal", "replace"]
    );
}

#[test]
fn results_and_handoff_are_sealed_idempotent_and_bounded() {
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let root = setup(scratch.path());
    let day = careerbrew_day::iso_day("2026-11-02").unwrap();
    let row = json!({"id": "pr:1", "at": "2026-11-02T08:00:00+00:00", "kind": "pr", "title": "SYNTHCANARY-rust17-direct"});
    assert_eq!(
        results::append(&root, std::slice::from_ref(&row), day).unwrap(),
        1
    );
    assert_eq!(results::append(&root, &[row], day).unwrap(), 0);
    let bytes = std::fs::read(root.join(results::relative(day))).unwrap();
    assert!(bytes.starts_with(b"CBV1\n"));
    assert!(!bytes.windows(9).any(|part| part == b"SYNTHCANA"));
    let error = handoff::item("prs", &"x".repeat(201), "", &[]).unwrap_err();
    assert_eq!(error.class, "ValueError");
    let item = handoff::add(&root, "prs", "Review one", "", day).unwrap();
    assert!(handoff::done(&root, item["id"].as_str().unwrap(), day).unwrap());
    assert!(!handoff::done(&root, "h-missing", day).unwrap());
}

#[test]
fn sent_text_calls_the_promise_seam_inside_the_sent_day_lock() {
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let root = setup(scratch.path());
    let probe = Probe {
        calls: RefCell::new(Vec::new()),
    };
    let receipt = pm_learn::Receipt {
        channel: "C0SYN",
        ts: "1.5",
    };
    pm_learn::save_sent(
        &root,
        "2026-10-27",
        "Billing: shipped.",
        Some(&receipt),
        &probe,
    )
    .unwrap();
    pm_learn::save_sent(&root, "2026-10-27", "Billing: manual.", None, &probe).unwrap();
    let calls = probe.calls.borrow();
    assert_eq!(calls.len(), 2);
    assert!(calls.iter().all(|(_, held)| *held), "{calls:?}");
    assert_eq!(calls[0].0.len(), 32);
    assert_eq!(calls[1].0, "");
    assert!(!root.join(pm_learn::receipt_relative("2026-10-27")).exists());
    // The project lock is taken after the sent-day lock, and nothing is written.
    pm_learn::save_sent(&root, "2026-10-28", "Plain text.", None, &ProsePromises).unwrap();
    assert!(root.join("work/.projects.yaml.lock").exists());
    assert!(!root.join("work/projects.yaml").exists());
}

#[test]
fn sent_promises_fold_unicode_and_preserve_distinct_url_targets() {
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let root = setup(scratch.path());
    let text = "Today: done.\nTomorrow\n- Ship the export\n- Ship the export\n  with tests";
    assert_eq!(bullets(text), vec!["Ship the export with tests".to_owned()]);
    let save = |body| pm_learn::save_sent(&root, "2026-10-27", body, None, &ProsePromises);
    save(text).unwrap();
    let before = careerbrew_projects::projects::load(&root).unwrap();
    assert_eq!(before.as_object().unwrap().len(), 1);
    save("Tomorrow\n- SHIP the export with tests").unwrap();
    assert_eq!(careerbrew_projects::projects::load(&root).unwrap(), before);
    save("Tomorrow\n- Straße https://EXAMPLE.com/Case?\n- STRASSE https://example.com/Case?\n- Straße https://example.com/case?\n- Straße https://example.com/Case").unwrap();
    let rows = careerbrew_projects::projects::load(&root).unwrap();
    let open = rows
        .as_object()
        .unwrap()
        .values()
        .filter(|r| r.get("archived_at").is_none())
        .collect::<Vec<_>>();
    assert_eq!(open.len(), 3);
    assert!(open
        .iter()
        .all(|row| row["sources"][0]["reference"] == true));
}

#[test]
fn edits_restore_only_automatic_removals_and_keep_manual_closures() {
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let root = setup(scratch.path());
    let day = "2026-10-30";
    let save = |body| pm_learn::save_sent(&root, day, body, None, &ProsePromises).unwrap();
    let body = "Tomorrow\n- Review\n- Ship";
    save(body);
    let records = || careerbrew_projects::projects::load(&root).unwrap();
    let before = records();
    let names: Vec<_> = before.as_object().unwrap().keys().collect();
    assert_eq!(names.len(), 2);
    let (manual, automatic) = (names[0], names[1]);
    assert_eq!(before[automatic]["promise"]["due"], "2026-11-02");
    careerbrew_projects::projects::close_promise(&root, manual, "dropped").unwrap();
    let closed = records();
    save("Today\n- Testing");
    assert_eq!(records()[automatic]["promise"]["pm_removed"], true);
    save(body);
    let restored = records();
    assert_eq!(restored[manual], closed[manual]);
    assert_eq!(restored[automatic], before[automatic]);
}

#[test]
fn the_handoff_deduplicates_only_promises_and_respects_closure() {
    use careerbrew_projects::promises;
    let _guard = ENV_LOCK.lock().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let root = setup(scratch.path());
    let link = "https://example.com/tracked";
    let name = promises::add(&root, "Review", "Team", "", link, "").unwrap();
    let manual = json!({"section":"promises","link":link});
    let other = json!({"section":"prs","link":link});
    let items = [manual, other.clone()];
    let live = handoff::with_promises(&root, &items, false).unwrap();
    assert_eq!(
        live,
        vec![
            other.clone(),
            json!({"id":name,"section":"promises","live":true,"link":link})
        ]
    );
    promises::close(&root, &name, "done").unwrap();
    assert_eq!(
        handoff::with_promises(&root, &items, true).unwrap(),
        vec![other]
    );
}

mod watch {
    use super::{setup, ENV_LOCK};
    use careerbrew_day::{
        results, value_error,
        watch::{run_cycle, state, Batch, Providers},
        Result,
    };
    use careerbrew_feed::{read_json, write_json};
    use chrono::{NaiveDate, NaiveDateTime};
    use serde_json::{json, Value};

    const STATE: &str = "day/watch.json";
    const CURSORS: &str = "day/cursors.json";

    struct Fake {
        now: NaiveDateTime,
        calls: Vec<String>,
        days: Vec<i64>,
        finishes: Vec<(bool, usize)>,
    }
    impl Providers for Fake {
        fn wall_time(&self) -> NaiveDateTime {
            self.now
        }
        fn collect(&mut self, name: &str, _: NaiveDate, days: i64) -> Result<Batch> {
            self.calls.push(name.into());
            if name == "changes" {
                return Err(value_error("synthetic failure"));
            }
            if name != "mail" {
                return Ok(Batch::default());
            }
            self.days.push(days);
            Ok(Batch {
                rows: vec![
                    json!({"id":"mail:demo","kind":"mail-interview","at":"2026-11-20T09:00:00","title":"synthetic"}),
                ],
                incomplete_mail: self.days.len() == 1,
            })
        }
        fn finish(&mut self, _: NaiveDate, rebuild: bool, mail: usize) -> Result<()> {
            self.finishes.push((rebuild, mail));
            Ok(())
        }
        fn usage(&self) -> (i64, f64) {
            (12, 11.5)
        }
    }

    #[test]
    fn partial_mail_retry_throttle_pause_and_history() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let _guard = ENV_LOCK.lock().unwrap();
        let root = &setup(temp.path());
        let mut fake = Fake {
            now: "2026-11-20T09:00:00".parse().unwrap(),
            calls: vec![],
            days: vec![],
            finishes: vec![],
        };
        let day = fake.now.date();
        write_json(
            root,
            STATE,
            &json!({"state":"on","cpu_history":vec![0;50],"pid":123}),
        )?;
        write_json(
            root,
            CURSORS,
            &json!({"mail":{"at":"2026-11-18T09:00:00","ok":true}}),
        )?;
        std::fs::write(root.join(format!("day/log-{day}.md")), "kept")?;
        assert_eq!(run_cycle(root, day, &mut fake)?["added"], 1);
        let cursors = read_json(root, CURSORS, Value::Null)?;
        assert_eq!(cursors["mail"]["last_good"], "2026-11-18T09:00:00");
        assert_eq!(cursors["mail"]["error"], "RuntimeError");
        assert_eq!(cursors["changes"]["error"], "ValueError");
        assert_eq!(
            fake.calls,
            ["feed", "evidence", "memory", "calendar", "mail", "changes"]
        );
        fake.calls.clear();
        assert_eq!(run_cycle(root, day, &mut fake)?["added"], 0);
        assert_eq!(fake.calls, ["evidence", "memory"]);
        fake.now += chrono::Duration::seconds(900);
        assert_eq!(run_cycle(root, day, &mut fake)?["added"], 0);
        assert_eq!(fake.days, [3, 3]);
        assert_eq!(fake.finishes, [(true, 1), (false, 0), (false, 0)]);
        assert_eq!(results::load(root, day)?.len(), 1);
        assert_eq!(
            read_json(root, CURSORS, Value::Null)?["mail"]["last_good"],
            "2026-11-20T09:15:00"
        );
        let mut saved = state(root)?;
        assert_eq!(saved["cpu_history"].as_array().unwrap().len(), 50);
        assert_eq!(saved["pid"], 123);
        saved["state"] = json!("paused");
        write_json(root, STATE, &saved)?;
        fake.calls.clear();
        run_cycle(root, day, &mut fake)?;
        assert!(fake.calls.is_empty());
        Ok(())
    }
}
