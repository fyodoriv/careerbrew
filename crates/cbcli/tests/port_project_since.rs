//! Source change reports (#109) on the native binary.
//! Synthetic data; expected values are the Python test's own constants.
mod port_home;
use port_home::Home;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

const NOW: &str = "2026-10-05T09:00:00+00:00";
const SINCE: [&str; 4] = ["work", "project", "check", "billing"];

fn recorded() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/http");
    path.to_str().unwrap().to_owned()
}

fn home() -> Home {
    let connectors = r#"{"connectors":[
        {"kind":"jira","token":"env:CB_T","base_url":"https://jira.example.com","email":"me@example.com"},
        {"kind":"github","token":"env:CB_T","user":"me"},
        {"kind":"gdocs","token":"env:CB_T"},
        {"kind":"slack","token":"env:CB_T"}]}"#;
    Home::new(&[("work/connectors.yaml", connectors)])
}

/// A file with the given age in days after the check.
fn file(home: &Home, name: &str, unix: u64) -> String {
    let path = home.base.join(name);
    std::fs::write(&path, "# notes\n").unwrap();
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(unix);
    std::fs::File::open(&path)
        .unwrap()
        .set_modified(time)
        .unwrap();
    path.to_str().unwrap().to_owned()
}

/// 2026-10-01 and 2026-10-06, 09:00 UTC.
const OLD: u64 = 1_790_845_200;
const NEW: u64 = 1_791_277_200;

fn add(home: &Home, sources: &[(&str, &str)]) {
    home.ok(
        NOW,
        &[
            "work",
            "project",
            "add",
            "billing",
            "--memory",
            "work/billing-notes.md",
        ],
    );
    for (kind, reference) in sources {
        home.ok(
            NOW,
            &["work", "project", "source", "billing", kind, reference],
        );
    }
}

fn stamp(home: &Home, now: &str, fixtures: &str, reference: &str) {
    let envs = [
        ("CAREERBREW_HTTP_FIXTURES", fixtures),
        ("CB_T", "synthetic"),
    ];
    let args = ["work", "project", "check", "billing", reference];
    let (code, out, err) = home.run_with(now, &envs, &args);
    assert_eq!(code, 0, "{out}{err}");
}

/// The report on the owner's terminal, or without reading when `read` is off.
fn since(home: &Home, now: &str, fixtures: &str, zone: &str, read: bool) -> String {
    let envs = [
        ("CAREERBREW_HTTP_FIXTURES", fixtures),
        ("CB_T", "synthetic"),
        ("TZ", zone),
        ("CAREERBREW_EVENTS", "on"),
    ];
    let args = [SINCE.as_slice(), &["--since"]].concat();
    if read {
        let (code, out) = home.tty(now, &envs, &args);
        assert_eq!(code, 0, "{out}");
        out
    } else {
        let (code, out, err) = home.run_with(now, &envs, &args);
        assert_eq!(code, 0, "{out}{err}");
        out
    }
}

/// The report line of one source.
fn line<'a>(report: &'a str, reference: &str) -> &'a str {
    report
        .lines()
        .find(|l| l.starts_with("  ") && l.contains(&format!(" {reference}  ")))
        .unwrap_or_else(|| panic!("{reference}: {report}"))
        .trim_start()
}

#[track_caller]
fn state(report: &str, reference: &str, start: &str, part: &str) {
    let found = line(report, reference);
    assert!(found.starts_with(start) && found.contains(part), "{found}");
}

#[test]
fn since_names_each_state_and_stamps_nothing() {
    let home = home();
    let (old, new) = (
        file(&home, "kickoff.md", OLD),
        file(&home, "design.md", NEW),
    );
    let mail = "https://outlook.office.com/mail/x";
    add(
        &home,
        &[
            ("repo", "acme/billing"),
            ("doc", "doc-prd-1"),
            ("doc", &old),
            ("doc", &new),
            ("url", mail),
        ],
    );
    for reference in ["acme/billing", "doc-prd-1", &old, &new] {
        stamp(&home, NOW, &recorded(), reference);
    }
    let before = home.read("work/projects.yaml");
    let report = since(&home, NOW, &recorded(), "UTC", true);
    state(
        &report,
        "acme/billing",
        "changed",
        "1 change(s) since 2026-10-05 09:00 UTC",
    );
    state(&report, "doc-prd-1", "changed", "2 change(s)");
    state(&report, &old, "unchanged", "since");
    state(&report, &new, "changed", "1 change(s)");
    state(
        &report,
        "work/billing-notes.md",
        "never read",
        "never checked",
    );
    state(&report, mail, "reference", "skipped");
    for (reference, prefix) in [
        ("acme/billing", "changed    repo     "),
        (old.as_str(), "unchanged  doc      "),
        ("work/billing-notes.md", "never read memory   "),
    ] {
        assert!(
            line(&report, reference).starts_with(&format!("{prefix}{reference}")),
            "{report}"
        );
    }
    assert!(report.contains("nothing stamped"), "{report}");
    assert!(report.contains("read these 4 of 5"), "{report}");
    assert!(
        report.contains("careerbrew work project check billing <ref>"),
        "{report}"
    );
    assert_eq!(home.read("work/projects.yaml"), before);
    let events = home.read("logs/events.jsonl");
    let event: Value =
        serde_json::from_str(events.lines().rfind(|l| l.contains("\"since\"")).unwrap()).unwrap();
    let mut fields = event.as_object().unwrap().clone();
    for stamp in ["ts", "ms", "v"] {
        fields.remove(stamp);
    }
    assert_eq!(
        Value::Object(fields),
        json!({"event": "work.project", "status": "ok", "action": "since", "count": 3}),
        "content-free"
    );

    // A source read and stamped after its last change is unchanged.
    stamp(
        &home,
        "2026-10-07T09:00:00+00:00",
        &recorded(),
        "acme/billing",
    );
    let later = since(&home, "2026-10-07T09:00:00+00:00", &recorded(), "UTC", true);
    state(&later, "acme/billing", "unchanged", "since");

    // With reading off only local files are compared.
    let off = since(&home, NOW, &recorded(), "UTC", false);
    state(&off, &old, "unchanged", "since");
    state(
        &off,
        "acme/billing",
        "unknown",
        "reading business data is off",
    );
    state(&off, "doc-prd-1", "unknown", "reading business data is off");
}

#[test]
fn a_url_is_unknown_without_a_fetch_and_a_read_error_names_its_reason() {
    let home = home();
    let page = "https://no-fixture.example.com/page";
    add(&home, &[("url", page), ("tracker", "PROJ-404")]);
    for reference in [page, "PROJ-404"] {
        stamp(&home, NOW, &recorded(), reference);
    }
    let report = since(&home, NOW, &recorded(), "UTC", true);
    state(&report, page, "unknown", "no change date");
    state(&report, "PROJ-404", "unknown", "tracker could not be read");
}

/// Recorded answers where a search for another day than `day` finds nothing,
/// as the services treat a bare date.
fn day_search(host: &str, key: &str, day: &str, hit: &Value, miss: &Value) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(host);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(format!("{key}.json")), miss.to_string()).unwrap();
    std::fs::write(folder.join(format!("{key}@{day}.json")), hit.to_string()).unwrap();
    dir
}

#[test]
fn a_chat_reply_after_the_check_is_a_change_whatever_the_day_or_time_zone() {
    for (zone, stamped, earlier, reply, day) in [
        (
            "UTC",
            "2026-10-05T22:30:00+00:00",
            1_791_237_600,
            1_791_241_800,
            "2026-10-03",
        ),
        (
            "America/Los_Angeles",
            "2026-10-06T02:00:00+00:00",
            1_791_250_200,
            1_791_255_600,
            "2026-10-04",
        ),
        (
            "Etc/GMT+12",
            "2026-10-05T01:00:00+00:00",
            1_791_160_200,
            1_791_165_600,
            "2026-10-03",
        ),
    ] {
        let hits = [earlier, reply].map(|at: i64| json!({"ts": format!("{at}.000000"), "permalink": "https://chat.example.com/p"}));
        let dir = day_search(
            "slack.com",
            "api_search.messages",
            &format!("after%3A{day}"),
            &json!({"ok": true, "messages": {"matches": hits}}),
            &json!({"ok": true, "messages": {"matches": []}}),
        );
        let fixtures = dir.path().to_str().unwrap();
        let home = home();
        add(&home, &[("chat", "#billing-eng")]);
        stamp(&home, stamped, fixtures, "#billing-eng");
        let report = since(&home, stamped, fixtures, zone, true);
        state(&report, "#billing-eng", "changed", "1 change(s)");
    }
}

/// A tracker whose own update is `parent` and whose children were updated at `kids`.
fn tracker(stamped: &str, zone: &str, day: &str, parent: &str, kids: &[&str]) -> String {
    let issue = json!({"key": "PROJ-7", "fields": {"summary": "Epic", "status": {"name": "In Progress"}, "updated": parent}});
    let children: Vec<Value> = kids
        .iter()
        .enumerate()
        .map(|(n, at)| json!({"key": format!("PROJ-{}", 70 + n), "fields": {"status": {"name": "In Progress"}, "updated": at}}))
        .collect();
    let dir = day_search(
        "jira.example.com",
        "rest_api_3_search_jql",
        day,
        &json!({"issues": children}),
        &json!({"issues": []}),
    );
    std::fs::write(
        dir.path()
            .join("jira.example.com/rest_api_3_issue_PROJ-7.json"),
        issue.to_string(),
    )
    .unwrap();
    let fixtures = dir.path().to_str().unwrap();
    let home = home();
    add(&home, &[("tracker", "PROJ-7")]);
    stamp(&home, stamped, fixtures, "PROJ-7");
    let report = since(&home, stamped, fixtures, zone, true);
    line(&report, "PROJ-7").to_owned()
}

#[test]
fn a_tracker_counts_its_own_update_and_each_child_updated_after_the_check() {
    for (zone, stamped, day, parent, kids, count) in [
        (
            "UTC",
            "2026-10-05T22:30:00+00:00",
            "2026-10-04",
            "2026-10-05T08:00:00.000+0000",
            &["2026-10-05T10:00:00.000+0000"][..],
            0,
        ),
        (
            "America/Los_Angeles",
            "2026-10-06T02:00:00+00:00",
            "2026-10-05",
            "2026-10-05T20:00:00.000+0000",
            &["2026-10-06T03:00:00.000+0000"][..],
            1,
        ),
        (
            "Etc/GMT+12",
            "2026-10-05T01:00:00+00:00",
            "2026-10-04",
            "2026-10-05T03:00:00.000+0000",
            &[
                "2026-10-05T02:00:00.000+0000",
                "2026-10-04T23:00:00.000+0000",
            ][..],
            2,
        ),
    ] {
        let found = tracker(stamped, zone, day, parent, kids);
        if count == 0 {
            assert!(found.starts_with("unchanged"), "{zone}: {found}");
        } else {
            assert!(
                found.starts_with("changed") && found.contains(&format!("{count} change(s)")),
                "{zone}: {found}"
            );
        }
    }
}

#[test]
fn times_are_compared_as_times_not_as_strings() {
    for (at, after) in [
        ("2026-10-05T06:00:00.000-0400", true),
        ("2026-10-05T04:00:00.000-0400", false),
        ("2026-10-06T09:00:00Z", true),
        ("2026-10-05T09:00:00", false),
        ("", true),
    ] {
        let found = tracker(NOW, "UTC", "2026-10-04", "2026-10-01T00:00:00Z", &[at]);
        let start = if after { "changed" } else { "unchanged" };
        assert!(found.starts_with(start), "{at:?}: {found}");
    }
}

#[test]
fn since_refuses_a_status_and_unknown_names_and_is_listed_for_agents() {
    let home = home();
    add(&home, &[("repo", "acme/billing")]);
    let before = home.read("work/projects.yaml");
    for (args, part) in [
        (
            &["billing", "--since", "--status", "x"][..],
            "stamps nothing",
        ),
        (&["billing", "nope", "--since"][..], "has no source nope"),
        (
            &["nobody", "--since"][..],
            "careerbrew work project add nobody",
        ),
    ] {
        let (code, out, _) = home.run(NOW, &[&["work", "project", "check"][..], args].concat());
        assert_eq!(code, 2, "{out}");
        assert!(out.contains(part), "{out}");
    }
    assert_eq!(home.read("work/projects.yaml"), before, "nothing stamped");
    let catalog = home.json(NOW, &["actions", "--json"]);
    let rows = catalog
        .as_array()
        .or_else(|| catalog["actions"].as_array())
        .unwrap();
    let check = rows
        .iter()
        .find(|row| row["name"] == "work.project.check")
        .unwrap();
    assert!(check["args"]
        .as_array()
        .unwrap()
        .iter()
        .any(|arg| arg["flag"] == "--since"));
    assert!(check["agent_note"]
        .as_str()
        .unwrap()
        .contains("stamp only the sources you read"));
}

/// Python's `_after(stamp, None)`: with no time to compare, an old child counts.
#[test]
fn absorbing_a_tracker_keeps_a_child_older_than_its_last_check() {
    let issue = json!({"key": "PROJ-7", "fields": {"summary": "Epic", "status": {"name": "In Progress"}, "updated": "2026-10-01T00:00:00.000+0000"}});
    let children = json!({"issues": [{"key": "PROJ-70", "fields": {"summary": "Old step", "status": {"name": "Done"}, "updated": "2026-10-01T00:00:00.000+0000"}}]});
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("jira.example.com");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("rest_api_3_issue_PROJ-7.json"),
        issue.to_string(),
    )
    .unwrap();
    std::fs::write(
        folder.join("rest_api_3_search_jql.json"),
        children.to_string(),
    )
    .unwrap();
    let fixtures = dir.path().to_str().unwrap();
    let home = home();
    home.write("work/billing-notes.md", "# billing\n");
    add(&home, &[("tracker", "PROJ-7")]);
    stamp(&home, NOW, fixtures, "PROJ-7");
    let envs = [
        ("CAREERBREW_HTTP_FIXTURES", fixtures),
        ("CB_T", "synthetic"),
    ];
    let args = ["work", "project", "absorb", "billing", "PROJ-7"];
    let (code, out) = home.tty(NOW, &envs, &args);
    assert_eq!(code, 0, "{out}");
    let notes = home.read("work/billing-notes.md");
    assert!(notes.contains("child PROJ-70: Done"), "{out}{notes}");
}
