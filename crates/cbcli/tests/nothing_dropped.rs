//! #3146: a command keeps the whole text and both items, or refuses with the
//! limit before it saves. Synthetic data only.
mod port_home;

use port_home::Home;
use serde_json::{json, Value};

const NOW: &str = "2026-10-20T09:00:00";
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");

fn home(files: &[(&str, &str)]) -> Home {
    let mut all = vec![SETTINGS];
    all.extend_from_slice(files);
    Home::new(&all)
}

/// `length` characters that end with `tail`.
fn long(length: usize, tail: &str) -> String {
    format!("{} {tail}", "a".repeat(length - tail.len() - 1))
}

#[test]
fn an_approval_is_never_saved_with_a_part_of_its_note() {
    let home = home(&[]);
    let detail = long(4100, "Never on production.");
    let ask = ["approvals", "request", "Ship it", "--detail", &detail];
    home.ok(NOW, &ask);
    let pending = home.read("approvals.json");
    assert!(pending.contains("Never on production."), "{pending}");
    let saved: Value = serde_json::from_str(&pending).unwrap();
    let id = saved[0]["id"].as_str().unwrap();

    let note = long(1018, "Only on staging.");
    let decide = |note: &str| {
        let args = ["approvals", "decide", id, "approved", "--note", note];
        home.tty(NOW, &[], &args)
    };
    let (code, said) = decide(&note);
    assert_eq!(code, 2, "{said}");
    assert!(
        said.contains("1018 characters; the limit is 1000"),
        "{said}"
    );
    assert_eq!(home.read("approvals.json"), pending);

    let fits = long(1000, "Only on staging.");
    let (code, said) = decide(&fits);
    assert_eq!(code, 0, "{said}");
    let after = home.read("approvals.json");
    let after: Value = serde_json::from_str(&after).unwrap();
    assert_eq!(after[0]["note"], json!(fits));
}

const FIRST_PAGE: &str = "12345678aaaaaaaaaaaaaaaaaaaaaaaa";
const SECOND_PAGE: &str = "12345678bbbbbbbbbbbbbbbbbbbbbbbb";

#[test]
fn two_notion_pages_with_one_short_name_both_stay() {
    let manifest = json!({"counts": {"pages": 3, "jobs": 0, "flashcards": 0, "plan": 0,
        "skills": 0, "stories": 0, "past_job": 0}});
    let pages = json!([
        {"id": FIRST_PAGE, "title": "Notes", "markdown": "First"},
        {"id": SECOND_PAGE, "title": "Notes", "markdown": "Second"},
        {"id": "87654321cccccccccccccccccccccccc", "title": "Alone", "markdown": "Third"},
    ]);
    let home = home(&[
        ("imports/notion/manifest.json", &manifest.to_string()),
        ("imports/notion/pages.json", &pages.to_string()),
    ]);
    home.ok(NOW, &["import", "notion"]);
    let file = |id: &str| format!("library/notion/notes-{id}.md");
    assert_eq!(home.read(&file(FIRST_PAGE)), "First");
    assert_eq!(home.read(&file(SECOND_PAGE)), "Second");
    // A name that only one page holds is the one it had before.
    assert_eq!(home.read("library/notion/alone-87654321.md"), "Third");
    let check = ["import", "notion", "--check"];
    assert!(home.ok(NOW, &check).contains("pages 3/3"));

    home.write(&file(SECOND_PAGE), "First");
    let (code, said, _) = home.run(NOW, &check);
    assert_eq!(code, 1, "{said}");
    assert!(said.contains("pages 2/3"), "{said}");
}

#[test]
fn two_events_whose_long_ids_share_a_start_both_stay() {
    let start = "a".repeat(200);
    let (planning, appointment) = (format!("{start}1"), format!("{start}2"));
    let home = home(&[]);
    let event = |id: &str, title: &str, personal: bool| {
        json!({"source": "chat", "id": id, "at": "2026-10-20T08:00:00Z", "title": title,
            "personal": personal})
        .to_string()
    };
    let add = |line: String| {
        home.write("event.jsonl", &line);
        let path = home.data.join("event.jsonl");
        home.ok(NOW, &["work", "feed", "add", path.to_str().unwrap()]);
    };
    let rows = || -> Vec<Value> {
        let text = home.read("work/feed/events.jsonl");
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    };
    add(event(&planning, "Planning", false));
    home.ok(NOW, &["work", "feed", "mark", &start, "work"]);
    add(event(&appointment, "Personal appointment", true));
    add(event(&planning, "Planning", false));
    add(event(&appointment, "Personal appointment", true));

    let rows = rows();
    assert_eq!(rows.len(), 2, "{rows:?}");
    let row = |id: &str| rows.iter().find(|row| row["id"] == id).unwrap().clone();
    let (first, second) = (row(&start), row(&appointment));
    assert_eq!(
        (&first["title"], &first["marked"]),
        (&json!("Planning"), &json!(false))
    );
    assert_eq!(first["personal"], json!(false));
    assert_eq!(second["title"], json!("Personal appointment"));
    assert_eq!(second["personal"], json!(true));
    assert!(
        second.get("marked").map_or(true, Value::is_null),
        "{second}"
    );
}

#[test]
fn two_pull_requests_with_near_titles_both_stay_in_the_day_log() {
    let row = |id: &str, kind: &str, title: &str| {
        json!({"id": id, "kind": kind, "title": title, "at": "2026-10-20T08:00:00+00:00"})
            .to_string()
    };
    let rows = [
        row("pr:example/shop#11", "pr", "Fix typo (#11)"),
        row("pr:example/shop#12", "pr", "Fix typo (#12)"),
        // The commit of the first pull request is the same action.
        row("git:shop:abc", "commit", "Fix typo (#11)"),
    ];
    let home = home(&[("day/2026-10-20.jsonl", &(rows.join("\n") + "\n"))]);
    home.ok("2026-10-20T17:00:00", &["day", "log"]);
    let log = home.read("day/log-2026-10-20.md");
    assert!(log.contains("Fix typo (#11)"), "{log}");
    assert!(log.contains("Fix typo (#12)"), "{log}");
    assert_eq!(log.matches("Fix typo").count(), 2, "{log}");
}

#[test]
fn a_task_keeps_the_whole_of_its_old_link() {
    let link = format!("https://example.com/{}", "a".repeat(281));
    let tasks = format!(
        "tasks:\n- id: t001\n  title: Synthetic old task\n  status: open\n  source: user\n  \
         impact: 4\n  urgency: 4\n  estimate_h: 0.5\n  link: {link}\n"
    );
    let home = home(&[("work/tasks.yaml", &tasks)]);
    home.ok(NOW, &["work", "task-set", "t001", "--impact", "2"]);
    let saved = home.read("work/tasks.yaml");
    assert!(saved.contains("impact: 2"), "{saved}");
    assert!(saved.contains(&link), "{saved}");
}
