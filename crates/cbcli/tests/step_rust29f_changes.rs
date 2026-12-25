//! The start's refresh after a change of the shipped company data (#1835):
//! parity with the Python CLI in synthetic homes.
mod common;
// Refresh supplies its own comparison for clock and usage fields.
#[allow(dead_code)]
#[path = "common/model.rs"]
mod model;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;

use common::*;
use refresh::*;

const NOW: &str = "2026-11-30T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ARGS: &[&str] = &["start", "--no-watch", "--no-web"];

/// A home whose console script names the checkout the binary came from:
/// a recording runs the pinned Python in another one.
fn started(setup: Setup) -> Home {
    let mut h = home(setup, false);
    native_checkout(&mut h);
    h
}

/// Edit the stored `changes` snapshot, as an upgrade of the shipped
/// knowledge leaves it behind.
fn edit_snapshot(h: &Home, edit: impl FnOnce(&mut serde_json::Value)) {
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), create)
    };
    let store =
        careerbrew_vault::store::Store::new(&h.data, !h.data.join(".plaintext").exists(), &keys);
    let path = h.data.join("changes/snapshot.json");
    let text = store.read_text(&path, None, false).unwrap().unwrap();
    let mut value = serde_json::from_str(&text).unwrap();
    edit(&mut value);
    store.write_text(&path, &value.to_string()).unwrap();
}

/// One company changed, one added and one removed since the snapshot.
fn move_companies(snapshot: &mut serde_json::Value) {
    let companies = snapshot["companies"].as_object_mut().unwrap();
    let ids: Vec<String> = companies.keys().take(2).cloned().collect();
    companies.insert(ids[0].clone(), "0000000000000000".into());
    companies.remove(&ids[1]);
    companies.insert("zz-synthetic".into(), "1111111111111111".into());
}

/// A company data change is noted by the refresh itself: the pivot rows,
/// their events, and a rebuild although today's log exists.
#[test]
fn a_company_change_is_noted_like_python() {
    strict(NOW);
    for (id, files) in [
        ("rust29f-company-plain", &[PLAIN][..]),
        ("rust29f-company-sealed", &[][..]),
    ] {
        let h = started(Setup {
            id,
            cli: &[ARGS],
            files,
        });
        edit_snapshot(&h, move_companies);
        age_cursors(&h);
        let want = run(&h, ARGS, &Side::Native, false);
        assert!(
            want.events.iter().any(|e| e.contains("changes.pivot")),
            "{id}: {:?}",
            want.events
        );
        assert!(want.stdout.contains("start: ok"), "{id}: {}", want.stdout);
        same(&h, ARGS, false, id);
    }
}

/// The start after that one serves the home with the pivot rows in it.
#[test]
fn a_start_after_a_noted_change_stays_native_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-company-again",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    edit_snapshot(&h, move_companies);
    age_cursors(&h);
    let first = run(&h, ARGS, &Side::Native, false);
    assert_eq!(first.code, Some(0), "{first:?}");
    age_cursors(&h);
    same(&h, ARGS, false, "after a noted change");
}

/// The row id holds no time, so a second change of one company on the same
/// day adds no result: `day watch once` counts 0 and keeps the log.
#[test]
fn a_second_change_on_one_day_counts_no_new_result_like_python() {
    strict(NOW);
    let once: &[&str] = &["day", "watch", "once"];
    let h = started(Setup {
        id: "rust29f-company-twice",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    edit_snapshot(&h, move_companies);
    age_cursors(&h);
    same(&h, once, false, "watch once notes the changes");
    edit_snapshot(&h, |snapshot| {
        let companies = snapshot["companies"].as_object_mut().unwrap();
        let id = companies.keys().next().unwrap().clone();
        companies.insert(id, "0000000000000000".into());
    });
    age_cursors(&h);
    let again = run(&h, once, &Side::Native, false);
    assert!(
        again.stdout.starts_with("cycle: 0 new result(s), "),
        "{}",
        again.stdout
    );
    same(&h, once, false, "watch once notes the same change again");
}

/// One watcher turn on each side: the native loop's and `watch.turn`. It
/// prints nothing on success, so the files and events are the result.
fn one_turn(h: &Home, side: &Side) -> Observed {
    restore(h);
    let mut cmd = match side {
        Side::Native => {
            let mut cmd = std::process::Command::new(BIN);
            cmd.args(["__day-watch", "--interval=1", "--turns=1"]);
            cmd
        }
        _ => {
            let mut cmd = std::process::Command::new(repo().join(".venv/bin/python"));
            cmd.args(["-m", "careerbrew.day.watch", "--turn", "--interval=1"]);
            cmd
        }
    };
    base(&mut cmd, h);
    if matches!(side, Side::Python) {
        cmd.env("CAREERBREW_NATIVE", "off");
    }
    let output = cmd.output().unwrap();
    let events = std::fs::read_to_string(h.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter(|row| !row.contains("day.watch."))
        .map(|row| mask_event(&normalize(row)))
        .collect();
    Observed {
        code: output.status.code(),
        stdout: String::new(),
        files: turn_files(h),
        events,
    }
}

/// The files without the loop's own bookkeeping, which a single Python turn
/// does not write: its two locks, its pid, start time and code stamp.
fn turn_files(h: &Home) -> Vec<String> {
    let mut files = masked_files(h);
    files.retain(|line| {
        !["day/watch.lock ", "day/watch.loop.lock "]
            .iter()
            .any(|lock| line.starts_with(lock))
    });
    for line in &mut files {
        let Some(json) = line.strip_prefix("day/watch.json {") else {
            continue;
        };
        let mut state: serde_json::Value = serde_json::from_str(&format!("{{{json}")).unwrap();
        let fields = state.as_object_mut().unwrap();
        for name in ["code_stamp", "pid", "started_at"] {
            fields.remove(name);
        }
        *line = format!("day/watch.json {state}");
    }
    files
}

fn same_turn(h: &Home, label: &str) {
    let start = oracle::start_with(h, &["day", "watch", "once"], |name, text| {
        if !matches!(name, "day/watch.json" | "day/cursors.json") {
            return text;
        }
        let mut value = serde_json::from_str(&text).unwrap();
        mask_json(&mut value);
        value.to_string()
    });
    let want = oracle::answer(&format!("turn/{label}"), serde_json::json!(start), || {
        oracle::result(&one_turn(h, &Side::Python))
    });
    let direct = one_turn(h, &Side::Native);
    assert!(
        direct.events.iter().any(|e| e.contains("day.cycle")),
        "{label}: no cycle"
    );
    assert_eq!(oracle::result(&direct), want, "{label}: the turn natively");
}

/// Edit `day/watch.json`, sealed or not.
fn edit_state(h: &Home, edit: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>)) {
    let path = h.data.join("day/watch.json");
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), create)
    };
    let store =
        careerbrew_vault::store::Store::new(&h.data, !h.data.join(".plaintext").exists(), &keys);
    let text = store.read_text(&path, None, false).unwrap().unwrap();
    let mut state: serde_json::Value = serde_json::from_str(&text).unwrap();
    edit(state.as_object_mut().unwrap());
    store.write_text(&path, &state.to_string()).unwrap();
}

const TASKS: &str = "tasks:\n- id: t1\n  title: Ship the parser cleanup\n  status: open\n  impact: 4\n  est: 2\n  source: user\n";
const SHIPPED: &str = "{\"id\": \"pr:example/app#7\", \"at\": \"2026-11-30T08:10:00\", \"kind\": \"pr\", \"title\": \"Ship the parser cleanup\", \"source\": \"evidence\", \"origin\": \"user\"}\n";

/// A company change on a work day: the watcher's turn notes it, rebuilds
/// the inbox and the saved log, and keeps the day's plan; the next turn
/// works beside the pivot rows.
#[test]
fn a_work_turn_notes_a_company_change_like_python() {
    strict(NOW);
    for (id, files, results) in [
        ("rust29f-work-plain", &[PLAIN][..], Some(SHIPPED)),
        ("rust29f-work-sealed", &[][..], None),
    ] {
        let h = started(Setup {
            id,
            cli: &[ARGS],
            files,
        });
        // Added after the start: a replay builds that home natively, and a
        // native start does not serve tasks.
        let mut inputs = vec![("work/tasks.yaml", TASKS)];
        inputs.extend(results.map(|rows| ("day/2026-11-30.jsonl", rows)));
        for (rel, text) in inputs {
            let path = h.data.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        // On, without starting a watcher.
        edit_state(&h, |state| {
            state.insert("state".into(), "on".into());
        });
        edit_snapshot(&h, move_companies);
        age_cursors(&h);
        same_turn(&h, id);
        let first = one_turn(&h, &Side::Native);
        assert!(
            first.events.iter().any(|e| e.contains("changes.pivot")),
            "{id}: {:?}",
            first.events
        );
        // The loop's pid, start time and lock differ on every run.
        edit_state(&h, |state| {
            for name in ["code_stamp", "pid", "started_at"] {
                state.remove(name);
            }
        });
        std::fs::remove_file(h.data.join("day/watch.loop.lock")).unwrap();
        age_cursors(&h);
        same_turn(&h, &format!("{id}-again"));
    }
}

/// The watcher's turn in a home with tasks re-plans after a ladder change,
/// with the full planner.
#[test]
fn a_work_turn_replans_after_a_ladder_change_like_python() {
    strict(NOW);
    let mut h = started(Setup {
        id: "rust29f-work-ladder",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    with_env(&mut h, "CAREERBREW_LLM", "off");
    std::fs::write(h.data.join("work/tasks.yaml"), TASKS).unwrap();
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    edit_snapshot(&h, |snapshot| {
        snapshot["ladders"]["generic-swe"] = "0000000000000000".into();
    });
    age_cursors(&h);
    let turn = one_turn(&h, &Side::Native);
    assert!(
        turn.events.iter().any(|e| e.contains("work.promo")),
        "{:?}",
        turn.events
    );
    same_turn(&h, "rust29f-work-ladder");
}

/// A changed ladder or plugin set re-assesses the promotion case before the
/// page: the start writes the document, its coverage row and the plan, and
/// the start after it serves the home with those files.
#[test]
fn a_replan_change_is_served_like_python() {
    type Edit = fn(&mut serde_json::Value);
    let ladder: Edit = |snapshot| {
        snapshot["ladders"]["generic-swe"] = "0000000000000000".into();
    };
    // A plugin of the stored source set that is gone.
    let plugin: Edit = |snapshot| {
        snapshot["plugins"]["zz-synthetic"] = "0000000000000000".into();
    };
    let both: Edit = |snapshot| {
        snapshot["ladders"]["generic-swe"] = "0000000000000000".into();
        snapshot["plugins"]["zz-synthetic"] = "0000000000000000".into();
    };
    strict(NOW);
    for (id, files, edit) in [
        ("rust29f-both", &[PLAIN][..], both),
        ("rust29f-ladder-plain", &[PLAIN][..], ladder),
        ("rust29f-ladder-sealed", &[][..], ladder),
        ("rust29f-plugin-gone", &[PLAIN][..], plugin),
    ] {
        let mut h = started(Setup {
            id,
            cli: &[ARGS],
            files,
        });
        with_env(&mut h, "CAREERBREW_LLM", "off");
        edit_snapshot(&h, edit);
        age_cursors(&h);
        let want = run(&h, ARGS, &Side::Native, false);
        assert!(
            want.events.iter().any(|e| e.contains("work.promo")),
            "{id}: {:?}",
            want.events
        );
        assert!(want.stdout.contains("start: ok"), "{id}: {}", want.stdout);
        same(&h, ARGS, false, id);
        age_cursors(&h);
        same(&h, ARGS, false, &format!("{id}-again"));
    }
}

fn ladder_changed(snapshot: &mut serde_json::Value) {
    snapshot["ladders"]["generic-swe"] = "0000000000000000".into();
}

/// The local route of `config/models.yaml`. `start` serves only the checkout
/// it was built from, so the fake model listens where that file points.
const LOCAL_MODEL: &str = "localhost:11434";

/// A home that may reach the local route.
fn local_model_home(id: &'static str) -> Home {
    let mut h = started(Setup {
        id,
        cli: &[ARGS],
        files: &[PLAIN],
    });
    with_env(&mut h, MODEL_SERVERS, LOCAL_MODEL);
    with_env(&mut h, "NO_PROXY", "*");
    h
}

/// A model reply with no choice marks the source and adds no result row: the
/// start counts 0 and keeps the saved log, and so does the watcher's turn of
/// a home with tasks. One test, because the route has one port.
#[test]
fn a_failed_replan_counts_nothing_like_python() {
    let listener = std::net::TcpListener::bind("127.0.0.1:11434").unwrap();
    let (_, asked) = model::serve(listener, "200 OK", serde_json::json!({"choices": []}));
    strict(NOW);
    let h = local_model_home("rust29f-model-fails");
    edit_snapshot(&h, ladder_changed);
    age_cursors(&h);
    let want = run(&h, ARGS, &Side::Native, false);
    assert!(
        want.events.iter().any(|e| e.contains("day.source.error")),
        "{:?}",
        want.events
    );
    assert!(
        !h.data.join("day/2026-11-30.jsonl").exists(),
        "a failed re-plan adds no result"
    );
    same(&h, ARGS, false, "rust29f-model-fails");

    let h = local_model_home("rust29f-work-model-fails");
    std::fs::write(h.data.join("work/tasks.yaml"), TASKS).unwrap();
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    edit_snapshot(&h, ladder_changed);
    age_cursors(&h);
    let turn = one_turn(&h, &Side::Native);
    assert!(
        turn.events.iter().any(|e| e.contains("day.source.error")),
        "{:?}",
        turn.events
    );
    same_turn(&h, "rust29f-work-model-fails");
    assert!(asked.load(std::sync::atomic::Ordering::SeqCst) > 0);
}

/// A re-plan the refresh cannot serve: a folder where the promotion document
/// goes. The start hands over before any write.
#[test]
fn a_replan_beside_a_folder_at_its_document_goes_to_python() {
    strict(NOW);
    let mut h = started(Setup {
        id: "rust29f-blocked",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    with_env(&mut h, "CAREERBREW_LLM", "off");
    std::fs::create_dir_all(h.data.join("out/promo-generic-swe-senior.md")).unwrap();
    edit_snapshot(&h, ladder_changed);
    age_cursors(&h);
    let tree = || {
        let mut rows = Vec::new();
        walk(&h.data, &h.data, &mut rows);
        rows
    };
    let before = tree();
    assert_refused(&h, ARGS, "a folder at the promotion document");
    assert_eq!(tree(), before, "a handed-over start writes nothing");
}

/// A stored row with no id stops the results append, so that home is handed
/// over before anything is written.
#[test]
fn a_change_beside_a_result_with_no_id_goes_to_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-ladder",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    let row = "{\"at\": \"2026-11-30T08:10:00\", \"kind\": \"pivot\", \"title\": \"old\", \"source\": \"changes\", \"origin\": \"user\"}\n";
    std::fs::create_dir_all(h.data.join("day")).unwrap();
    std::fs::write(h.data.join("day/2026-11-30.jsonl"), row).unwrap();
    edit_snapshot(&h, move_companies);
    age_cursors(&h);
    assert_refused(&h, ARGS, "a result row with no id");
}

/// A first start that stopped half-way through `init`: some examples are
/// written and `profile.yaml` is not. The next start writes the rest.
#[test]
fn a_start_finishes_a_half_made_data_folder_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-half-init",
        cli: &[&["init"]],
        files: &[PLAIN],
    });
    remove(&h, &["profile.yaml", "work/sources.yaml", "mail.yaml"]);
    same(&h, ARGS, false, "half init");
}

/// An install that lost example files but kept `profile.yaml`: no `init`
/// runs and the start serves the folder as it is.
#[test]
fn a_start_serves_an_install_with_missing_examples_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-lost-examples",
        cli: &[&["init"]],
        files: &[PLAIN],
    });
    remove(&h, &["settings.yaml", "day/calendars.yaml", "mail.yaml"]);
    same(&h, ARGS, false, "lost examples");
}

/// Delete data files from the home and from the copy each side restores.
fn remove(h: &Home, rels: &[&str]) {
    for rel in rels {
        std::fs::remove_file(h.data.join(rel)).unwrap();
    }
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
}
