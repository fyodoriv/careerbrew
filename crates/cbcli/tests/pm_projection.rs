//! Native PM draft, evidence and change token regressions on synthetic files.
use careerbrew_day::{
    pm_learn,
    pm_report::{self, Settings},
};
use careerbrew_vault::transfer::Context;
use careerbrew_web::{
    acts,
    version::{files_version, CHANGE_DIRS},
};
use chrono::{Datelike, TimeZone};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

const DAY: &str = "2026-10-16";

fn save(ctx: &Context, text: &str) {
    acts::post(ctx, "/api/pm/draft", &json!({"day":DAY,"text":text}))
        .expect("native save")
        .expect("valid draft");
}

fn report(root: &Path) -> Value {
    let day = json!({"day":DAY,"done":{},"details":{"planned":[
        {"task":"t001","project":"Billing","title":"Verify invoice export"},
        {"task":"t002","project":"Search","title":"Check indexing delay"}
    ]}});
    let settings = Settings {
        title: "Daily update",
        via: "email",
        to: "",
        slack_source: false,
        ladder: ("generic-swe", "senior"),
    };
    pm_report::report(root, &day, &settings, &[], &|date| {
        date.weekday().num_days_from_monday() < 5
    })
    .unwrap()
}

fn timestamp(path: &Path, hour: u32, minute: u32) {
    let zone = careerbrew_feed::local_zone();
    let time = zone
        .with_ymd_and_hms(2026, 10, 16, hour, minute, 0)
        .single()
        .unwrap();
    fs::File::options()
        .append(true)
        .open(path)
        .unwrap()
        .set_modified(time.into())
        .unwrap();
}

// The report reads HOME and TZ. Only the child inherits the temporary root.
#[test]
fn edit_and_reset_keep_times_and_notes_attached_to_the_displayed_lines() {
    if std::env::var_os("CB_PM_PROJECTION_CHILD").is_none() {
        let temp = tempfile::tempdir().unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "edit_and_reset_keep_times_and_notes_attached_to_the_displayed_lines",
            ])
            .env_clear()
            .env("CB_PM_PROJECTION_CHILD", "1")
            .env("HOME", temp.path())
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(temp.path().join("records")),
            )
            .env("CAREERBREW_KEY_FILE", temp.path().join("key"))
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_ENCRYPT", "off")
            .env("CAREERBREW_NOW", "2026-10-16T16:00")
            .env("TZ", std::env::var("TZ").unwrap_or_else(|_| "UTC".into()))
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && log.contains("1 passed"), "{log}");
        return;
    }
    let ctx = Context::from_env().unwrap();
    let root = &ctx.root;
    fs::create_dir_all(root.join("work")).unwrap();
    fs::create_dir_all(root.join("day")).unwrap();
    let task = |id, result| json!({"id":id,"title":"Review","measured_impact":{"result":result,"evidence":["https://example.com/proof"]}});
    fs::write(
        root.join("work/tasks.yaml"),
        json!({"tasks":[task("t001","invoices export again"),task("t002","indexing delay fell")]})
            .to_string(),
    )
    .unwrap();
    assert_eq!(report(root)["updated_at"], "");
    let log = root.join(format!("day/log-{DAY}.md"));
    fs::write(&log, "synthetic day").unwrap();
    timestamp(&log, 15, 45);
    let original = report(root);
    assert_eq!(original["edited"], false);
    assert!(original["updated_at"]
        .as_str()
        .unwrap()
        .starts_with("2026-10-16T15:45"));
    timestamp(&log, 9, 10);
    let draft = original["body"].as_str().unwrap();
    let lines: Vec<_> = draft.lines().collect();
    assert_eq!(lines.len(), 2);
    let notes = original["why"].as_array().unwrap();
    assert_eq!(notes.len(), 2);
    assert_eq!(
        notes[0]["note"],
        "Checked: invoices export again (1 evidence link)."
    );
    assert_eq!(
        notes[1]["note"],
        "Checked: indexing delay fell (1 evidence link)."
    );
    let edit="Today:\n• Verify the invoice guide\n• Check the fallback path\n\nTomorrow:\n• Review the release checklist";
    save(&ctx, edit);
    timestamp(&root.join(format!("day/pm-{DAY}.md")), 15, 45);
    let changed = report(root);
    assert_eq!(changed["body"], edit);
    assert_eq!(changed["edited"], true);
    assert!(changed["updated_at"]
        .as_str()
        .unwrap()
        .starts_with("2026-10-16T15:45"));
    let rows = changed["why"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    for (row, line) in rows
        .iter()
        .zip(edit.lines().filter_map(|s| s.strip_prefix("• ")))
    {
        assert_eq!(row["label"], line);
        assert!(row["note"].as_str().unwrap().starts_with("Not sure:"));
    }
    let duplicate = format!("{}\nBilling: plan a new reconciliation check.", lines[0]);
    save(&ctx, &duplicate);
    let changed = report(root);
    assert_eq!(changed["body"], duplicate);
    let rows = changed["why"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["note"], notes[0]["note"]);
    assert!(rows[1]["note"].as_str().unwrap().starts_with("Not sure:"));
    save(&ctx, "");
    let reset = report(root);
    assert_eq!(reset["edited"], false);
    assert_eq!(reset["body"], original["body"]);
    assert_eq!(reset["why"], original["why"]);
    assert!(reset["updated_at"]
        .as_str()
        .unwrap()
        .starts_with("2026-10-16T09:10"));
}

#[test]
fn only_empty_control_locks_leave_the_version_unchanged() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let token = || files_version(root, CHANGE_DIRS);
    let before = token();
    pm_learn::with_sent_lock(root, DAY, || Ok(())).unwrap();
    assert_eq!(token(), before);
    fs::create_dir(root.join("work")).unwrap();
    fs::write(root.join("day/seed.md"), "seed").unwrap();
    let before = token();
    fs::write(root.join("day/.pm-edits.jsonl.lock"), "").unwrap();
    assert_eq!(token(), before);
    for (name, data) in [
        ("day/pm-sent-2026-10-16.md", "synthetic sent text"),
        (
            "day/pm-sent-receipt-2026-10-16.json",
            r#"{"id":"synthetic"}"#,
        ),
        ("day/.pm-sent-2026-10-16.lock.extra", ""),
        ("work/.pm-sent-2026-10-16.lock", ""),
        ("day/.pm-sent-2026-10-16.lock", "unexpected"),
        ("day/pm-edits.jsonl", "synthetic history"),
        ("day/.pm-edits.jsonl.lock.extra", ""),
        ("work/.pm-edits.jsonl.lock", ""),
        ("day/.pm-edits.jsonl.lock", "unexpected"),
    ] {
        let before = token();
        fs::write(root.join(name), data).unwrap();
        assert_ne!(token(), before, "{name}");
    }
}
