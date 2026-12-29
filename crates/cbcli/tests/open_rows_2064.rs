//! Cases of `tests/unit` that no Rust test held (#2064). Synthetic data only.

use careerbrew_reports::review::{self, Num};
use careerbrew_vault::canon::Canon;
use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;

/// No zone: the native writers take the zone from the settings or `TZ`.
const NOW: &str = "2026-11-20T09:00:00";

/// A synthetic plain home with these files.
fn home(files: &[(&str, &str)]) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    for (name, text) in [(".plaintext", "")].iter().chain(files) {
        put(temp.path(), name, text);
    }
    temp
}

fn put(home: &Path, name: &str, text: &str) {
    let path = home.join("data").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn read(home: &Path, name: &str) -> String {
    std::fs::read_to_string(home.join("data").join(name)).unwrap()
}

/// The exit code and everything the command said.
fn run(home: &Path, now: &str, args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.join("data")),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", now)
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), said)
}

fn ok(home: &Path, args: &[&str]) -> String {
    let (code, said) = run(home, NOW, args);
    assert_eq!(code, Some(0), "{args:?}: {said}");
    said
}

fn git(repo: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "commit.gpgsign=false", "-c", "user.name=T"])
        .args(args)
        .current_dir(repo)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

#[test]
fn collect_reads_only_the_authors_commits_once_and_tags_them() {
    let repo = tempfile::tempdir().unwrap();
    let dir = repo.path();
    git(dir, &["init", "-q", "-b", "main"]);
    for (n, (email, subject)) in [
        ("me@example.com", "feat: launch export"),
        ("other@example.com", "fix: theirs"),
        ("me@example.com", "fix: flaky test"),
    ]
    .iter()
    .enumerate()
    {
        std::fs::write(dir.join(format!("f{n}.txt")), "x\n".repeat(n + 1)).unwrap();
        git(dir, &["add", "."]);
        let email = format!("user.email={email}");
        git(dir, &["-c", &email, "commit", "-q", "-m", subject]);
    }
    let sources = format!(
        "sources:\n- {{kind: git, path: '{}', authors: [me@example.com]}}\n",
        dir.display()
    );
    let temp = home(&[("work/sources.yaml", &sources)]);
    let first = ok(temp.path(), &["work", "collect"]);
    assert!(
        first.contains("2 new, 2 total, 0 source error(s)"),
        "{first}"
    );
    let again = ok(temp.path(), &["work", "collect"]);
    assert!(again.contains("0 new, 2 total"), "{again}");
    let rows: Vec<Value> = read(temp.path(), "work/evidence.jsonl")
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let tags = |title: &str| {
        let row = rows.iter().find(|r| r["title"] == title).unwrap();
        row["tags"].as_array().unwrap().clone()
    };
    assert_eq!(rows.len(), 2);
    assert_eq!(tags("feat: launch export"), [json!("delivery")]);
    assert!(tags("fix: flaky test").contains(&json!("quality")));
}

#[test]
fn collect_counts_a_bad_source_and_goes_on() {
    let temp = home(&[(
        "work/sources.yaml",
        "sources:\n- {kind: git, path: /nonexistent-synthetic/repo}\n",
    )]);
    let (code, said) = run(temp.path(), NOW, &["work", "collect"]);
    // The run finishes and counts the source; exit 1 says it failed, as in Python.
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("0 new, 0 total, 1 source error(s)"), "{said}");
}

#[test]
fn the_promotion_document_names_the_evidence_and_what_is_missing() {
    let row = |id: usize, title: &str, tag: &str| {
        let at = "2026-11-01T00:00:00+00:00";
        json!({"id": format!("e{id}"), "title": title, "tags": [tag], "at": at}).to_string() + "\n"
    };
    let mut log: String = (0..30)
        .map(|n| row(n, "feat: shipped thing", "delivery"))
        .collect();
    log += &row(30, "Wrote design doc for queue", "design");
    let temp = home(&[("work/evidence.jsonl", &log)]);
    ok(temp.path(), &["work", "promo"]);
    let doc = read(temp.path(), "out/promo-generic-swe-senior.md");
    assert!(doc.contains("## What is missing"), "{doc}");
    assert!(doc.contains("shipped thing"), "{doc}");
}

#[test]
fn a_near_due_date_and_a_promotion_gap_move_tasks_up_the_plan() {
    let task = |id: &str, title: &str, urgency: u8, rest: &str| {
        format!(
            "- {{id: {id}, title: {title}, impact: 3, urgency: {urgency}, estimate_h: 2, status: open, {rest}}}\n"
        )
    };
    let tasks = format!(
        "tasks:\n{}{}{}",
        task("t001", "routine bug", 3, "competencies: []"),
        task("t002", "write design doc", 3, "competencies: [design]"),
        task(
            "t003",
            "deadline thing",
            4,
            "competencies: [], due: '2026-11-21'"
        ),
    );
    let temp = home(&[("work/tasks.yaml", &tasks)]);
    let said = ok(temp.path(), &["work", "plan", "--hours", "4"]);
    assert!(said.contains("plan: 4h of 4h"), "{said}");
    let ids: Vec<&str> = said
        .lines()
        .filter_map(|line| line.strip_prefix("- ")?.split_whitespace().next())
        .collect();
    assert_eq!(ids, ["t003", "t002"], "{said}");
}

#[test]
fn a_review_says_keep_watch_or_pivot_and_no_data() {
    // `work done` rewrites only the layout `store.write_yaml` writes.
    let tasks = "tasks:\n- id: t001\n  title: a\n  impact: 3\n  urgency: 3\n  estimate_h: 2\n  status: open\n";
    let temp = home(&[
        ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
        ("work/tasks.yaml", tasks),
    ]);
    ok(temp.path(), &["work", "done", "t001", "6"]);
    let row = |said: &str, metric: &str| -> Vec<String> {
        said.lines()
            .find(|line| line.get(9..).is_some_and(|name| name.starts_with(metric)))
            .unwrap_or_else(|| panic!("no {metric}: {said}"))
            .split_whitespace()
            .map(str::to_owned)
            .collect()
    };
    let said = ok(temp.path(), &["review"]);
    let saved: Value = serde_json::from_str(&read(temp.path(), "review.jsonl")).unwrap();
    let ids = saved["status"].as_object().unwrap();
    assert!(ids.contains_key("estimate_ratio"));
    let leaks = ids
        .keys()
        .filter(|id| {
            !said.contains(&format!("{} [{id}]", careerbrew_web::label(id)))
                || said
                    .lines()
                    .any(|line| line.split_whitespace().nth(1) == Some(id.as_str()))
        })
        .count();
    assert_eq!(leaks, 0, "{said}");
    let ratio = row(&said, "Estimate ratio [estimate_ratio]");
    assert_eq!(ratio[0], "PIVOT", "{said}");
    assert!(ratio.len() > 5, "a pivot names its action: {said}");
    assert_eq!(row(&said, "Score separation")[0], "no-data", "{said}");
    // The same ratio of 3 against the owner's own lines.
    for (success, pivot, status) in [(4, 5, "KEEP"), (1, 4, "WATCH")] {
        let goals = format!("metrics:\n  estimate_ratio: {{success: {success}, pivot: {pivot}}}\n");
        put(temp.path(), "goals.yaml", &goals);
        let said = ok(temp.path(), &["review"]);
        assert_eq!(row(&said, "Estimate ratio")[0], status, "{said}");
    }
    // The dashboard words the lines of a lower-is-better metric that way.
    let goals = "metrics:\n  estimate_ratio: {success: 1.3, pivot: 2.0}\n";
    put(temp.path(), "goals.yaml", goals);
    ok(temp.path(), &["review", "--html"]);
    let page = read(temp.path(), "out/dashboard.html");
    let ratio = page
        .split("<li>")
        .filter_map(|row| row.split_once("</li>"))
        .map(|(item, _)| item)
        .find(|item| item.starts_with("PIVOT: estimate_ratio = "))
        .unwrap();
    assert!(
        ratio.contains("(keep \u{2264} 1.3, pivot &gt; 2.0)"),
        "{ratio}"
    );
    // A goal where higher is better, which is the default.
    let goal = vec![
        (Canon::Str("success".into()), Canon::Float(0.8)),
        (Canon::Str("pivot".into()), Canon::Float(0.4)),
    ];
    for (value, status) in [(0.9, "KEEP"), (0.5, "WATCH"), (0.3, "PIVOT")] {
        let value = Some(Num::Float(value));
        assert_eq!(review::status(value, &goal), Some(status), "{value:?}");
    }
}

#[test]
fn a_planned_block_uses_the_median_of_its_projects_own_ratios() {
    let ratio = |task: &str, value: f64| {
        let at = "2026-11-01T10:00:00";
        json!({"metric": "estimate_ratio", "value": value, "at": at, "task": task, "source": "user"})
            .to_string()
            + "\n"
    };
    let metrics: String = ["b1", "b2", "b3"]
        .iter()
        .map(|task| ratio(task, 2.0))
        .chain((0..5).map(|n| ratio(&format!("other{n}"), 1.0)))
        .collect();
    let temp = home(&[
        ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
        ("metrics.jsonl", &metrics),
        (
            "work/projects.yaml",
            "projects:\n  billing:\n    tasks: [b1, b2, b3, t001]\n    sources: []\n",
        ),
        (
            "work/tasks.yaml",
            "tasks:\n- {id: t001, title: a, impact: 3, urgency: 3, estimate_h: 1, competencies: [], status: open, source: user}\n",
        ),
    ]);
    ok(temp.path(), &["day", "plan"]);
    let plan: Value = serde_json::from_str(&read(temp.path(), "day/plan-2026-11-20.json")).unwrap();
    let block = plan["schedule"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["task"] == "t001")
        .unwrap_or_else(|| panic!("no block: {plan}"));
    let at = |key: &str| {
        let text = block[key].as_str().unwrap();
        chrono::DateTime::parse_from_str(text, "%Y-%m-%dT%H:%M%:z")
            .map(|t| t.naive_local())
            .unwrap_or_else(|e| panic!("{text}: {e}"))
    };
    assert_eq!((at("end") - at("start")).num_minutes(), 120, "{plan}");
}

// ---------- the Today closed-ask count (issue #377) ----------

const AS_OF: &str = "2026-11-03T12:00:00-04:00";
const EVENTS: &str = "work/feed/events.jsonl";

/// The web API reads the environment of this process. One test at a time.
static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Feed {
    temp: tempfile::TempDir,
    _env: std::sync::MutexGuard<'static, ()>,
}

impl Feed {
    fn new(rows: &[Value]) -> Self {
        let env = ENV
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let temp = home(&[(
            "settings.yaml",
            "timezone: Etc/GMT+4\nwork_start: '09:00'\nwork_end: '17:30'\nfeed_ask_overdue_hours: 8\n",
        )]);
        std::env::set_var("HOME", temp.path());
        std::env::set_var(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(temp.path().join("data")),
        );
        std::env::set_var("CAREERBREW_KEY_FILE", temp.path().join("synthetic.key"));
        std::env::set_var("CAREERBREW_EVENTS", "off");
        std::env::set_var("CAREERBREW_NOW", AS_OF);
        std::env::set_var("DO_NOT_TRACK", "1");
        std::env::set_var("TZ", "UTC");
        let feed = Self { temp, _env: env };
        put(feed.temp.path(), EVENTS, "");
        feed.add(rows);
        feed
    }

    fn add(&self, rows: &[Value]) {
        let mut text = read(self.temp.path(), EVENTS);
        for row in rows {
            text += &format!("{row}\n");
        }
        put(self.temp.path(), EVENTS, &text);
    }

    fn mark(&self, id: &str, value: &str, clock: &str) {
        let args = ["work", "feed", "mark", id, value];
        // The native `mark` refuses a `Z` pin, which Python takes (#2081).
        let now = format!("2026-11-03T{clock}+00:00");
        let (code, said) = run(self.temp.path(), &now, &args);
        assert_eq!(code, Some(0), "{said}");
        let row = self.saved(id);
        if value == "ask" {
            assert!(row.get("ask_mark").is_none(), "{row}");
            assert!(row.get("ask_marked_at").is_none(), "{row}");
        } else {
            assert_eq!(row["ask_mark"], value, "{row}");
            assert_eq!(row["ask_marked_at"], stamp(clock), "{row}");
        }
    }

    fn saved(&self, id: &str) -> Value {
        read(self.temp.path(), EVENTS)
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|row| row["id"] == id)
            .unwrap_or_else(|| panic!("no saved row {id}"))
    }

    /// A legacy mark has no time, and no writer makes one now.
    fn drop_mark_time(&self, id: &str) {
        let text: String = read(self.temp.path(), EVENTS)
            .lines()
            .map(|line| {
                let mut row: Value = serde_json::from_str(line).unwrap();
                if row["id"] == id {
                    let row = row.as_object_mut().unwrap();
                    row.remove("ask_marked_at").unwrap();
                }
                format!("{row}\n")
            })
            .collect();
        put(self.temp.path(), EVENTS, &text);
    }

    /// `GET /api/feed/asks`, which must leave the event file as it was.
    fn asks(&self, query: &str) -> Value {
        use careerbrew_web::{http::Request, server};
        let path = self.temp.path().join("data").join(EVENTS);
        let saved = || {
            let changed = std::fs::metadata(&path).unwrap().modified().unwrap();
            (std::fs::read(&path).unwrap(), changed)
        };
        let before = saved();
        let state = server::State::new(
            careerbrew_vault::transfer::Context::from_env().unwrap(),
            4173,
            Some("synthetic".into()),
            std::path::PathBuf::new(),
        );
        let request = Request {
            method: "GET".into(),
            target: format!("/api/feed/asks{query}"),
            headers: vec![
                ("Host".into(), "127.0.0.1:4173".into()),
                ("X-Careerbrew-Token".into(), "synthetic".into()),
            ],
            http09: false,
        };
        let server::Outcome::Answer(answer) = state.handle(&request, b"") else {
            panic!("handed over");
        };
        assert_eq!(answer.status, 200);
        assert!(saved() == before, "the view changed the events");
        let view: Value = serde_json::from_slice(&answer.body).unwrap();
        let mut keys: Vec<&str> = view
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.retain(|key| *key != "closed_today");
        keys.sort_unstable();
        assert_eq!(keys, ["asks", "events", "limit", "overdue_hours", "total"]);
        view
    }
}

fn stamp(clock: &str) -> String {
    format!("2026-11-03T{clock}Z")
}

fn event(id: &str, thread: &str, clock: &str, actor: &str, triage: &str) -> Value {
    json!({"id": id, "source": "slack", "kind": "dm", "thread": format!("slack:synthetic-{thread}"),
        "at": stamp(clock), "title": format!("Synthetic {id}"), "actor": actor,
        "to_me": triage == "act", "personal": false, "triage": triage,
        "url": format!("https://example.com/synthetic/{id}")})
}

fn ask(id: &str, thread: &str, clock: &str) -> Value {
    event(id, thread, clock, "other", "act")
}

fn reply(id: &str, thread: &str, clock: &str) -> Value {
    event(id, thread, clock, "me", "noise")
}

fn personal(mut row: Value) -> Value {
    row["personal"] = json!(true);
    row
}

/// The open ask ids, after the total is checked against them.
fn open(view: &Value) -> Vec<&str> {
    let ids: Vec<&str> = view["asks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(view["total"], ids.len(), "{view}");
    ids
}

#[test]
fn only_the_first_reply_of_the_local_day_counts_as_closed_today() {
    let feed = Feed::new(&[
        ask("ask-a", "a", "03:40:00"),
        reply("reply-a-first", "a", "03:59:59"),
        reply("reply-a-repeat", "a", "04:01:00"),
        ask("ask-b", "b", "03:50:00"),
        reply("reply-b-first", "b", "04:00:00"),
        reply("reply-b-repeat", "b", "05:00:00"),
        ask("ask-b-later", "b", "05:30:00"),
    ]);
    let view = feed.asks("");
    assert_eq!(open(&view), ["ask-b-later"]);
    assert_eq!(view["closed_today"], 1);
}

#[test]
fn done_and_undo_marks_keep_the_closed_today_count() {
    let feed = Feed::new(&[
        ask("manual-current", "manual-current", "04:15:00"),
        ask("manual-prior", "manual-prior", "03:15:00"),
    ]);
    feed.mark("manual-prior", "done", "03:59:00");
    feed.add(&[reply("reply-prior", "manual-prior", "04:30:00")]);
    let view = feed.asks("");
    assert_eq!(open(&view), ["manual-current"]);
    assert_eq!(view["closed_today"], 0);
    let closed = || {
        let view = feed.asks("");
        assert!(open(&view).is_empty(), "{view}");
        assert_eq!(view["closed_today"], 1, "{view}");
    };
    feed.mark("manual-current", "done", "05:00:00");
    closed();
    feed.add(&[reply("reply-current", "manual-current", "06:00:00")]);
    closed();
    feed.mark("manual-current", "ask", "07:00:00");
    closed();
}

#[test]
fn equal_unrelated_teammate_and_future_replies() {
    let feed = Feed::new(&[
        ask("equal", "equal", "05:00:00"),
        reply("equal-reply", "equal", "05:00:00"),
        ask("unrelated", "unrelated", "05:10:00"),
        reply("unrelated-reply", "different", "06:00:00"),
        ask("teammate", "teammate", "05:20:00"),
        event("teammate-reply", "teammate", "06:00:00", "other", "noise"),
        ask("future", "future", "05:30:00"),
        reply("future-reply", "future", "16:00:01"),
    ]);
    let view = feed.asks("");
    assert_eq!(open(&view), ["teammate", "unrelated"]);
    assert_eq!(view["closed_today"], 1);
}

#[test]
fn private_rows_and_undated_marks_are_not_counted() {
    let feed = Feed::new(&[
        personal(ask("personal", "personal", "05:00:00")),
        reply("personal-answer", "personal", "06:00:00"),
        ask("not-an-ask", "not-an-ask", "05:10:00"),
        reply("not-an-ask-reply", "not-an-ask", "06:00:00"),
        ask("legacy-done", "legacy-done", "05:20:00"),
        ask("personal-reply-ask", "personal-reply", "05:30:00"),
        personal(reply("personal-reply", "personal-reply", "06:00:00")),
    ]);
    feed.mark("not-an-ask", "not-ask", "06:30:00");
    feed.mark("legacy-done", "done", "06:40:00");
    feed.drop_mark_time("legacy-done");
    let view = feed.asks("");
    assert!(open(&view).is_empty(), "{view}");
    assert_eq!(view["closed_today"], 0);
}

#[test]
fn the_totals_do_not_depend_on_the_page_size() {
    let ids: Vec<String> = (0..52).map(|n| format!("open-{n:02}")).collect();
    let mut rows: Vec<Value> = ids.iter().map(|id| ask(id, id, "12:00:00")).collect();
    for id in ["closed-a", "closed-b"] {
        rows.push(ask(id, id, "05:00:00"));
        rows.push(reply(&format!("{id}-reply"), id, "06:00:00"));
    }
    let feed = Feed::new(&rows);
    let expected: Vec<Value> = ids
        .iter()
        .rev()
        .map(|id| {
            json!({"id": id, "source": "slack", "kind": "dm", "at": stamp("12:00:00"),
                "title": format!("Synthetic {id}"),
                "url": format!("https://example.com/synthetic/{id}"),
                "waiting_minutes": 240, "work_minutes": 180, "overdue": false})
        })
        .collect();
    for (query, length) in [("", 50), ("?limit=1", 1), ("?limit=52", 52)] {
        assert_eq!(
            feed.asks(query),
            json!({"asks": &expected[..length], "total": 52, "limit": 1000, "events": 56,
                "overdue_hours": 8, "closed_today": 2}),
            "{query}"
        );
    }
}
