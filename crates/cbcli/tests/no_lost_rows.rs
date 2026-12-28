//! A row one command saved is still there after any other command (#3061).
//! Each case starts the second writer between the read and the write of the
//! first one, or stops the first one there.

mod port_home;

use careerbrew_vault::lock::with_lock;
use port_home::Home;
use std::os::unix::fs::PermissionsExt;
use std::process::Stdio;
use std::time::{Duration, Instant};

const NOW: &str = "2026-12-01T17:00:00+00:00";
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// Long enough for a command that takes no lock to have written.
const WAIT: Duration = Duration::from_secs(2);

#[test]
fn an_edit_keeps_what_another_command_saved_while_the_editor_was_open() {
    let home = Home::new(&[SETTINGS, ("goals.yaml", "goals: []\n")]);
    let target = home.data.join("goals.yaml");
    let editor = home.base.join("editor.sh");
    let script = format!(
        "#!/bin/sh\nprintf 'goals: [theirs]\\n' > '{}'\nprintf 'goals: [mine]\\n' > \"$1\"\n",
        target.display()
    );
    std::fs::write(&editor, script).unwrap();
    std::fs::set_permissions(&editor, std::fs::Permissions::from_mode(0o755)).unwrap();
    let envs = [("EDITOR", editor.to_str().unwrap())];
    let (code, said) = home.tty(NOW, &envs, &["data", "edit", "goals.yaml"]);
    assert_eq!(home.read("goals.yaml"), "goals: [theirs]\n", "{said}");
    assert!(said.contains("changed while the editor was open"), "{said}");
    assert_eq!(code, 1, "{said}");
}

#[test]
fn a_personal_mark_keeps_the_evidence_that_arrives_meanwhile() {
    const EVENT: &str = "{\"id\": \"e1\", \"source\": \"github\", \"at\": \"2026-12-01T09:00:00+00:00\", \"title\": \"CANARY one\"}\n";
    const OLD: &str = "{\"id\": \"e1\", \"title\": \"CANARY one\"}\n";
    const NEW: &str = "{\"id\": \"e2\", \"title\": \"CANARY two\"}\n";
    let home = Home::new(&[
        SETTINGS,
        ("work/feed/events.jsonl", EVENT),
        ("work/evidence.jsonl", OLD),
    ]);
    let log = home.data.join("work/evidence.jsonl");
    let mut child = with_lock(&log, || {
        let mut command = home.command(NOW, &[], &["work", "feed", "mark", "e1", "personal"]);
        let child = command.stdout(Stdio::null()).spawn().unwrap();
        std::thread::sleep(WAIT);
        assert_eq!(home.read("work/evidence.jsonl"), OLD, "no rewrite yet");
        home.write("work/evidence.jsonl", &format!("{OLD}{NEW}"));
        child
    })
    .unwrap();
    assert!(child.wait().unwrap().success());
    let kept = home.read("work/evidence.jsonl");
    assert!(kept.contains("CANARY two"), "{kept}");
    assert!(!kept.contains("CANARY one"), "{kept}");
}

#[test]
fn the_next_run_finishes_a_day_end_that_stopped_half_way() {
    let work = "day/work-2026-12-01.json";
    let home = Home::new(&[SETTINGS, (work, "{\"day\": \"2026-12-01\"}")]);
    let end = |home: &Home| {
        let day: serde_json::Value = serde_json::from_str(&home.read(work)).unwrap();
        day["end"].clone()
    };
    let lock = |day: &str| home.data.join(format!("day/handoff-2026-12-{day}.json"));
    // The first run claims the end, then waits for the handoff and is killed.
    with_lock(&lock("01"), || {
        with_lock(&lock("02"), || {
            let mut command = home.command(NOW, &[], &["day", "end"]);
            command.stdout(Stdio::null()).stderr(Stdio::null());
            let mut child = command.spawn().unwrap();
            let started = Instant::now();
            while end(&home).is_null() {
                assert!(started.elapsed() < Duration::from_secs(60), "no claim");
                std::thread::sleep(Duration::from_millis(50));
            }
            std::thread::sleep(WAIT);
            child.kill().unwrap();
            child.wait().unwrap();
        })
        .unwrap();
    })
    .unwrap();
    assert!(end(&home)["handoff"].is_null(), "{}", end(&home));
    let said = home.ok(NOW, &["day", "end"]);
    assert!(!said.contains("already ended"), "{said}");
    let done = end(&home);
    assert!(done["handoff"].is_object(), "{done}");
    assert!(done["pid"].is_null(), "{done}");
    assert!(home.ok(NOW, &["day", "end"]).contains("already ended"));
}

#[test]
fn a_day_end_that_cannot_start_leaves_the_stopped_claim_as_it_is() {
    let work = "day/work-2026-12-01.json";
    // No process has this id, and a file stands where the pages go.
    let claim = "{\"day\": \"2026-12-01\", \"end\": {\"at\": \"2026-12-01T16:00:00+00:00\", \"by\": \"owner\", \"pid\": 2000000000}}";
    let home = Home::new(&[SETTINGS, (work, claim), ("out/reports", "")]);
    let (code, out, err) = home.run(NOW, &["day", "end"]);
    assert_ne!(code, 0, "{out}{err}");
    assert_eq!(home.read(work), claim);
    std::fs::remove_file(home.data.join("out/reports")).unwrap();
    home.ok(NOW, &["day", "end"]);
    let day: serde_json::Value = serde_json::from_str(&home.read(work)).unwrap();
    assert!(day["end"]["handoff"].is_object(), "{day}");
    assert!(day["end"]["pid"].is_null(), "{day}");
}

/// #3141: the week refresh takes the lock the editor takes on each file it
/// writes, so a save of the editor stays.
#[test]
fn a_week_refresh_keeps_what_the_editor_saves_meanwhile() {
    const WEEK: &str = "work/one-to-one/week-2026-11-30.md";
    const DRAFT: &str = "day/pm-2026-12-01.md";
    const INDEX: &str = "work/one-to-one/index.md";
    const OWN: &str = "My own synthetic paragraph\n";
    let files = [
        (
            "settings.yaml",
            "timezone: Etc/UTC\none_to_one_week_page: true\n",
        ),
        (
            "work/one-to-one/directions.yaml",
            "- name: Zyqx\n  words: [search]\n",
        ),
        (
            "day/pm-sent-2026-11-30.md",
            "Today\n- search: In draft: synthetic change https://example.com/pull/2\n",
        ),
        (WEEK, "# One-to-one, week of 2026-11-30\n"),
        (
            DRAFT,
            "Today\n- search: Shipped the synthetic change https://example.com/pull/2\n",
        ),
        (INDEX, "# One-to-one weeks\n\n"),
    ];
    for (name, added) in [
        (WEEK, "pull/2"),
        (DRAFT, "worked on"),
        (INDEX, "week-2026-11-30"),
    ] {
        let home = Home::new(&files);
        let old = home.read(name);
        let mut child = with_lock(&home.data.join(name), || {
            let mut command = home.command(NOW, &[], &["work", "proofs", "list", "--week-page"]);
            let child = command.stdout(Stdio::null()).spawn().unwrap();
            std::thread::sleep(WAIT);
            assert_eq!(home.read(name), old, "{name}: no save while it is locked");
            home.write(name, &format!("{old}{OWN}"));
            child
        })
        .unwrap();
        assert!(child.wait().unwrap().success(), "{name}");
        let kept = home.read(name);
        assert!(kept.contains(OWN), "{name}: {kept}");
        assert!(kept.contains(added), "{name}: {kept}");
    }
}
