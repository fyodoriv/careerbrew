//! Standup windows, matching, saved rows and private output (#110, #1835).
mod port_home;

use port_home::Home;
use serde_json::{json, Value};

const MONDAY: &str = "2026-10-19T09:00:00-04:00";
const ZONE: &str = "timezone: Etc/GMT+4\n";
// The web front reads the data folder and clock from the test process.
static WEB_HOME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn jsonl(rows: &[Value]) -> String {
    rows.iter().map(|row| format!("{row}\n")).collect()
}

/// A home whose saved evidence is `rows`, as Python's `_evidence` writes them.
fn home(settings: &str, rows: &[Value]) -> Home {
    let rows: Vec<Value> = rows
        .iter()
        .map(|row| {
            let mut row = row.clone();
            row["tags"] = json!([]);
            row["origin"] = "user".into();
            row
        })
        .collect();
    Home::new(&[
        ("settings.yaml", settings),
        ("work/evidence.jsonl", &jsonl(&rows)),
    ])
}

fn pass_rows(home: &Home, now: &str, rows: &Value) {
    let file = home.base.join("rows.json");
    std::fs::write(&file, rows.to_string()).unwrap();
    home.ok(now, &["work", "standup", "--rows", file.to_str().unwrap()]);
}

fn feed_add(home: &Home, now: &str, lines: &[Value]) {
    let file = home.base.join("feed.jsonl");
    std::fs::write(&file, jsonl(lines)).unwrap();
    home.ok(now, &["work", "feed", "add", file.to_str().unwrap()]);
}

fn view(home: &Home, now: &str) -> Value {
    let _web = WEB_HOME.lock().unwrap_or_else(|held| held.into_inner());
    let (status, body) = home.get(now, "/api/standup").expect("native answers");
    assert_eq!(status, 200, "{body}");
    body
}

fn named<'a>(report: &'a Value, list: &str, key: &str, name: &str) -> &'a Value {
    report[list]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item[key] == name)
        .unwrap_or_else(|| panic!("no {name} in {}", report[list]))
}

fn each(items: &Value, key: &str) -> Vec<Value> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item[key].clone())
        .collect()
}

fn note(id: &str, title: &str, at: &str) -> Value {
    json!({"id":id,"kind":"note","title":title,"at":at})
}

fn commit(id: &str, repo: &str, title: &str, at: &str) -> Value {
    json!({"id":id,"kind":"commit","repo":repo,"title":title,"at":at})
}

fn pr(id: &str, title: &str, url: &str, at: &str) -> Value {
    json!({"id":id,"kind":"pr","repo":"acme/shop","title":title,"url":url,"at":at})
}

fn moved(id: &str, title: &str, at: &str) -> Value {
    json!({"id":id,"source":"jira","kind":"transition","actor":"me","at":at,"title":title})
}

#[test]
fn window_counts_from_the_last_standup_that_ended() {
    let home = home(ZONE, &[]);
    let window = view(&home, "2026-10-20T09:00:00-04:00")["window"].clone();
    assert_eq!(window["start"], "2026-10-19T10:00:00-04:00");
    assert_eq!(window["since"], "Mon Oct 19, 10:00");
    for (extra, time, since) in [
        ("", "10:05", "Fri Oct 16, 10:00"),
        ("", "10:15", "Mon Oct 19, 10:00"),
        ("standup_minutes: 30\n", "10:15", "Fri Oct 16, 10:00"),
    ] {
        home.write(
            "settings.yaml",
            &format!("{ZONE}standup_window: since-last\n{extra}"),
        );
        let report = view(&home, &format!("2026-10-19T{time}:00-04:00"));
        assert_eq!(report["window"]["since"], since);
    }
}

#[test]
fn the_window_uses_the_standup_zone() {
    let home = home(
        "timezone: Etc/GMT+4\nstandup_window: since-last\nstandup_tz: America/Los_Angeles\nstandup_time: '09:30'\n",
        &[],
    );
    // 09:30 in Los Angeles: Tuesday's standup has just started.
    let window = view(&home, "2026-10-20T12:30:00-04:00")["window"].clone();
    assert_eq!(window["since"], "Mon Oct 19, 09:30");
    assert_eq!(window["tz"], "America/Los_Angeles");
    let window = view(&home, "2026-10-20T13:00:00-04:00")["window"].clone();
    assert_eq!(window["since"], "Tue Oct 20, 09:30");
}

#[test]
fn evidence_times_without_an_offset_use_the_configured_zone_not_dropped() {
    let row =
        |id: &str, title: &str, at: &str| json!({"id":id,"kind":"external","title":title,"at":at});
    let home = home(
        "timezone: Etc/GMT+4\nstandup_tz: America/Los_Angeles\n",
        &[
            row(
                "acme:1",
                "Moved the ledger job to the new queue",
                "2026-10-19T10:30:00",
            ),
            row("acme:2", "Drafted the rollback plan", "2026-10-19T09:30:00"),
            row("acme:3", "A row with a broken time", "yesterday"),
        ],
    );
    let report = view(&home, "2026-10-20T08:00:00-07:00");
    let titles: Vec<Value> = report["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| each(&group["actions"], "title"))
        .collect();
    assert_eq!(titles, [json!("Moved the ledger job to the new queue")]);
}

#[test]
fn ticket_keys_are_read_only_for_configured_projects() {
    let row = commit(
        "git:shop:abc111",
        "shop",
        "fix: decode UTF-8 file names for PROJ-12 and ISO-8601 dates",
        "2026-10-16T15:00:00-04:00",
    );
    let keys = |rows: Value| {
        let home = home(ZONE, std::slice::from_ref(&row));
        pass_rows(&home, MONDAY, &rows);
        let report = view(&home, MONDAY);
        each(
            &named(&report, "groups", "label", "Other work")["actions"],
            "keys",
        )
    };
    let project = json!({"rows":[{"title":"Ledger","owner":"me","keys":["PROJ-40"]}]});
    assert_eq!(keys(project), [json!(["PROJ-12"])]);
    // No configured project: no keys at all.
    let none = json!({"rows":[{"title":"Ledger","owner":"me"}]});
    assert_eq!(keys(none), [json!([])]);
}

#[test]
fn a_utf_8_commit_is_other_work_with_no_ticket() {
    let home = home(
        ZONE,
        &[commit(
            "git:shop:aaa111",
            "shop",
            "fix: decode UTF-8 file names",
            "2026-10-16T15:00:00-04:00",
        )],
    );
    pass_rows(
        &home,
        MONDAY,
        &json!({"rows":[{"title":"Order export","owner":"me","keys":["PROJ-12"]}]}),
    );
    let report = view(&home, MONDAY);
    let other = named(&report, "groups", "label", "Other work");
    assert_eq!(each(&other["actions"], "keys"), [json!([])]);
    assert_eq!(
        other["talking_point"],
        "Decode UTF-8 file names (1 commit)."
    );
    assert_eq!(report["rows"], json!([]));
}

#[test]
fn feed_project_titles_can_be_null() {
    let home = home(ZONE, &[]);
    let line = |id: &str, at: &str, title: &str, project: Value| {
        let mut row = moved(id, title, at);
        row["project"] = project;
        row
    };
    feed_add(
        &home,
        MONDAY,
        &[
            line(
                "jira:1",
                "2026-10-16T15:00:00Z",
                "Moved a ticket to review",
                Value::Null,
            ),
            line(
                "jira:2",
                "2026-10-16T16:00:00Z",
                "Closed a ticket",
                json!({"title":null}),
            ),
            line(
                "jira:3",
                "2026-10-16T17:00:00Z",
                "Started a ticket",
                json!({"title":"Billing"}),
            ),
        ],
    );
    let saved: std::collections::BTreeMap<String, String> = home
        .read("work/feed/events.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .map(|row| {
            let field = |key: &str| row[key].as_str().unwrap_or("absent").to_owned();
            (field("id"), field("project"))
        })
        .collect();
    let expected = [("jira:1", ""), ("jira:2", ""), ("jira:3", "Billing")]
        .map(|(id, project)| (id.to_owned(), project.to_owned()));
    assert_eq!(saved, expected.into());
    pass_rows(
        &home,
        MONDAY,
        &json!([{"title":"No project","owner":"Ana","project":null},{"title":"Billing","owner":"Sam","project":"billing"}]),
    );
    let report = view(&home, MONDAY);
    let billing = named(&report, "rows", "title", "Billing");
    assert_eq!(
        each(&billing["actions"], "title"),
        [json!("Started a ticket")]
    );
    assert_eq!(each(&billing["actions"], "via"), [json!("project Billing")]);
    assert!(!each(&report["rows"], "title").contains(&json!("No project")));
    let other = named(&report, "groups", "label", "Other work");
    let mut titles: Vec<String> = each(&other["actions"], "title")
        .iter()
        .map(|title| title.as_str().unwrap().to_owned())
        .collect();
    titles.sort();
    assert_eq!(titles, ["Closed a ticket", "Moved a ticket to review"]);
}

#[test]
fn tooling_precedes_aliases_and_only_whole_words_match() {
    let at = "2026-10-16T15:00:00-04:00";
    let home = home(
        ZONE,
        &[
            commit("git:tools:abc111", "tools", "feat: export tool", at),
            commit("git:shop:def222", "shop", "feat: export as CSV", at),
            note("note:1", "Reviewed the queue design", at),
            note("note:2", "Cleaned the catalog page", at),
        ],
    );
    pass_rows(
        &home,
        MONDAY,
        &json!({
            "rows":[{"title":"Order export","owner":"me","aliases":["export","log"]}],
            "groups":[{"label":"Tooling","repos":["tools"],"never_rows":true},{"label":"Reviews","aliases":["reviewed"]}]
        }),
    );
    let report = view(&home, MONDAY);
    assert_eq!(each(&report["rows"], "title"), [json!("Order export")]);
    assert_eq!(
        each(&report["rows"][0]["actions"], "title"),
        [json!("feat: export as CSV")]
    );
    assert_eq!(
        each(&report["groups"], "label"),
        [json!("Tooling"), json!("Reviews"), json!("Other work")]
    );
    for (index, title) in [
        "feat: export tool",
        "Reviewed the queue design",
        "Cleaned the catalog page",
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            each(&report["groups"][index]["actions"], "title"),
            [json!(title)]
        );
    }
}

#[test]
fn rows_show_only_when_your_work_matched_yours_too() {
    let home = home(
        "timezone: Etc/GMT+4\nstandup_me: ['Jane Doe']\n",
        &[
            note(
                "note:1",
                "Paired with Sam on PROJ-31 retries",
                "2026-10-16T13:00:00-04:00",
            ),
            note(
                "note:2",
                "Wrote the PROJ-21 export spec",
                "2026-10-16T14:00:00-04:00",
            ),
        ],
    );
    let row = |title: &str, status: &str, owner: &str, key: &str| json!({"title":title,"status":status,"owner":owner,"keys":[key]});
    pass_rows(
        &home,
        MONDAY,
        &json!([
            row("Billing ledger", "To do", "me", "PROJ-40"),
            row("Order export", "In review", "jane doe", "PROJ-21"),
            row("Checkout retries", "In progress", "Sam Lee", "PROJ-31"),
            row("Search ranking", "In progress", "Ana", "PROJ-50"),
        ]),
    );
    let report = view(&home, MONDAY);
    assert_eq!(
        each(&report["rows"], "title"),
        [json!("Order export"), json!("Checkout retries")]
    );
    assert_eq!(report["hidden"], 2);
    assert_eq!(
        named(&report, "rows", "title", "Order export")["mine"],
        true
    );
    let sam = named(&report, "rows", "title", "Checkout retries");
    assert_eq!(sam["mine"], false);
    assert_eq!(each(&sam["actions"], "via"), [json!("ticket PROJ-31")]);
}

#[test]
fn the_merged_line_keeps_repo_and_link_from_any_copy() {
    let url = "https://github.example.com/acme/shop/pull/15";
    let home = home(
        ZONE,
        &[commit(
            "git:shop:eee555",
            "shop",
            "fix: retry the export on timeout (#15)",
            "2026-10-16T14:00:00-04:00",
        )],
    );
    feed_add(
        &home,
        MONDAY,
        &[
            json!({"id":"gh:merge:15","source":"github","kind":"merge","actor":"me","at":"2026-10-16T18:30:00Z","title":"Merged PR #15","url":url}),
        ],
    );
    let report = view(&home, MONDAY);
    let actions = &named(&report, "groups", "label", "Other work")["actions"];
    assert_eq!(actions.as_array().unwrap().len(), 1, "{actions}");
    assert_eq!(actions[0]["repo"], "acme/shop");
    assert_eq!(actions[0]["url"], url);
    assert_eq!(
        actions[0]["title"],
        "fix: retry the export on timeout (#15)"
    );
}

#[test]
fn two_prs_with_the_same_title_stay_two_lines() {
    let url = |n: u8| format!("https://github.example.com/acme/shop/pull/{n}");
    let home = home(
        ZONE,
        &[
            pr(
                "pr:acme/shop#1",
                "fix: typo",
                &url(1),
                "2026-10-16T11:00:00-04:00",
            ),
            // A rebase merge: the commit has no number.
            commit(
                "git:shop:aaa000",
                "shop",
                "fix: typo",
                "2026-10-16T11:30:00-04:00",
            ),
            pr(
                "pr:acme/shop#2",
                "fix: typo",
                &url(2),
                "2026-10-16T12:00:00-04:00",
            ),
        ],
    );
    let report = view(&home, MONDAY);
    let actions = &named(&report, "groups", "label", "Other work")["actions"];
    let mut urls = each(actions, "url");
    urls.sort_by_key(Value::to_string);
    assert_eq!(urls, [json!(url(1)), json!(url(2))]);
    let mut kinds = each(actions, "kinds");
    kinds.sort_by_key(|kinds| kinds.as_array().unwrap().len());
    assert_eq!(kinds, [json!(["pr"]), json!(["pr", "commit"])]);
}

#[test]
fn two_feed_events_with_one_title_on_two_tickets_stay_two_lines_on_their_rows() {
    let home = home(ZONE, &[]);
    pass_rows(
        &home,
        MONDAY,
        &json!([{"title":"Row A","owner":"me","keys":["PROJ-1"]},{"title":"Row B","owner":"me","keys":["PROJ-2"]}]),
    );
    let line = |n: u8, at: &str| {
        let mut row = moved(&format!("jira:t{n}"), "Moved a ticket to review", at);
        row["url"] = format!("https://jira.example.com/browse/PROJ-{n}").into();
        row
    };
    feed_add(
        &home,
        MONDAY,
        &[
            line(1, "2026-10-16T15:00:00Z"),
            line(2, "2026-10-16T16:00:00Z"),
        ],
    );
    let report = view(&home, MONDAY);
    assert_eq!(report["counts"]["actions"], 2);
    for (title, id, key) in [
        ("Row A", "jira:t1", "PROJ-1"),
        ("Row B", "jira:t2", "PROJ-2"),
    ] {
        let actions = &named(&report, "rows", "title", title)["actions"];
        assert_eq!(each(actions, "ids"), [json!([id])]);
        assert_eq!(each(actions, "keys"), [json!([key])]);
    }
    let said = named(&report, "rows", "title", "Row B")["talking_point"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(!said.starts_with("No new work"), "{said}");
}

#[test]
fn a_note_and_a_feed_event_of_one_action_are_one_line() {
    let home = home(
        ZONE,
        &[note(
            "note:c",
            "Reviewed the queue design",
            "2026-10-16T13:00:00-04:00",
        )],
    );
    feed_add(
        &home,
        MONDAY,
        &[
            json!({"id":"gdocs:c1","source":"gdocs","kind":"comment","actor":"me","at":"2026-10-16T17:30:00Z","title":"Reviewed the queue design","url":"https://docs.example.com/d/1"}),
        ],
    );
    let report = view(&home, MONDAY);
    let actions = &named(&report, "groups", "label", "Other work")["actions"];
    assert_eq!(each(actions, "ids"), [json!(["note:c", "gdocs:c1"])]);
    assert_eq!(each(actions, "kinds"), [json!(["note", "feed"])]);
}

#[test]
fn bad_rows_name_the_fix_and_write_nothing() {
    let home = home(
        ZONE,
        &[note(
            "note:1",
            "Wrote the export spec",
            "2026-10-16T14:00:00-04:00",
        )],
    );
    std::fs::remove_file(home.data.join(".plaintext")).unwrap();
    home.ok(MONDAY, &["data", "encrypt"]);
    pass_rows(
        &home,
        MONDAY,
        &json!([{"title":"Order export","owner":"me","aliases":["export"]}]),
    );
    let path = home.data.join("work/standup.json");
    let saved = std::fs::read(&path).unwrap();
    // Kept encrypted at rest.
    assert!(!String::from_utf8_lossy(&saved).contains("Order export"));
    let file = home.base.join("bad.json");
    let args = ["work", "standup", "--rows", file.to_str().unwrap()];
    let fix = r#"fix: pass a JSON list of rows, each with a title, for example [{"title": "Order export", "status": "In review", "owner": "me", "keys": ["PROJ-12"]}]"#;
    for (bad, why) in [
        ("", format!("no rows ({fix}; an empty list [] clears them)")),
        (
            "[{title: ok}, {status: x}]",
            "row 2: missing title (fix: every row needs a title)".into(),
        ),
        (
            "[{title: ok, keys: ['proj 12']}]",
            "row 1: key 'proj 12' is not a ticket key such as PROJ-12".into(),
        ),
        (
            "{rows: [{title: ok}], groups: [{label: x}]}",
            "group 1: a group needs at least one of project, keys, repos, aliases (fix: for example {label: Tooling, repos: [agentbrew], never_rows: true})".into(),
        ),
        (
            r#"{"rows": [{"title": "cut off""#,
            format!("the rows are not JSON or YAML ({fix})"),
        ),
    ] {
        std::fs::write(&file, bad).unwrap();
        let (code, out, err) = home.run(MONDAY, &args);
        assert_eq!(code, 2, "{bad}: {out}{err}");
        assert_eq!(out, format!("error: {why}\n"), "{bad}");
        assert_eq!(std::fs::read(&path).unwrap(), saved, "{bad}");
    }
    // Match the saved row after all refusals, without re-supplying it.
    let report = view(&home, MONDAY);
    assert_eq!(report["has_rows"], true);
    assert_eq!(report["window"]["since"], "Fri Oct 16, 10:00");
    assert!(report["page"]
        .as_str()
        .unwrap()
        .ends_with("/out/standup.html"));
    assert_eq!(each(&report["rows"], "title"), [json!("Order export")]);
}

#[test]
fn the_page_puts_a_talking_point_first_then_status_then_evidence() {
    let url = "https://github.example.com/acme/shop/pull/12";
    let home = home(
        ZONE,
        &[
            pr(
                "pr:acme/shop#12",
                "feat: add the export endpoint (PROJ-21)",
                url,
                "2026-10-16T13:00:00-04:00",
            ),
            commit(
                "git:shop:fff666",
                "shop",
                "fix: retry the export on timeout (PROJ-21)",
                "2026-10-16T15:00:00-04:00",
            ),
            commit(
                "git:shop:fff777",
                "shop",
                "<script>alert(1)</script>",
                "2026-10-16T16:00:00-04:00",
            ),
        ],
    );
    pass_rows(
        &home,
        MONDAY,
        &json!([{"title":"Order <export>","status":"In review","owner":"me","keys":["PROJ-21"]}]),
    );
    let out = home.ok(MONDAY, &["work", "standup"]);
    let path = home.data.join("out/standup.html");
    assert!(out.contains(path.to_str().unwrap()), "{out}");
    let page = home.read("out/standup.html");
    let section = page
        .split(r#"class="row mine""#)
        .nth(1)
        .unwrap()
        .split("</section>")
        .next()
        .unwrap();
    let at = |class: &str| section.find(&format!(r#"class="{class}""#)).unwrap();
    assert!(
        at("talk") < at("status") && at("status") < at("evidence"),
        "{section}"
    );
    assert!(section.contains(r#"<ul class="talk"><li>Retry the export on timeout (1 commit).</li><li>Add the export endpoint (1 PR).</li></ul>"#), "{section}");
    assert!(section.contains("<b>Status:</b> In review"), "{section}");
    assert!(!page.contains("<script>") && page.contains("&lt;script&gt;"));
    assert!(section.contains("Order &lt;export&gt;"));
    assert!(section.contains(&format!(r#"href="{url}""#)));
    // The page loads nothing from the network.
    assert!(!page.contains("<link") && !page.contains("src="));
}

#[test]
fn cli_prints_counts_and_the_page_path_to_an_agent_never_titles() {
    let home = home(
        "",
        &[note(
            "note:9",
            "Wrote the PROJECTZEBRA export plan",
            "2026-10-16T13:00:00-04:00",
        )],
    );
    std::fs::remove_file(home.data.join("work/evidence.jsonl")).unwrap();
    let zone = [("TZ", "Etc/GMT+4")];
    let (code, out, err) = home.run_with(MONDAY, &zone, &["work", "standup"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("no rows to report on yet"), "{out}");
    home.write(
        "work/evidence.jsonl",
        &jsonl(&[json!({"id":"note:9","kind":"note","title":"Wrote the PROJECTZEBRA export plan","at":"2026-10-16T13:00:00-04:00","tags":[],"origin":"user"})]),
    );
    let rows = home.base.join("rows.json");
    std::fs::write(
        &rows,
        json!([{"title":"Order export","owner":"me"},{"title":"Search ranking","owner":"Ana"}])
            .to_string(),
    )
    .unwrap();
    let args = [
        "work",
        "standup",
        "--rows",
        rows.to_str().unwrap(),
        "--show",
    ];
    let (code, out, err) = home.run_with(MONDAY, &zone, &args);
    assert_eq!(code, 0, "{out}{err}");
    for said in [
        "standup since Fri Oct 16, 10:00 (Etc/GMT+4)",
        "rows: 0 shown (0 yours, 0 matched by your work), 2 with no update hidden, updated 09:00",
        "your actions: 1 (0 on rows, 1 in Other work)",
        "titles hidden",
    ] {
        assert!(out.contains(said), "{said}: {out}");
    }
    let page = home.data.join("out/standup.html");
    assert!(out.contains(page.to_str().unwrap()), "{out}");
    assert!(
        !out.contains("PROJECTZEBRA") && !out.contains("Order export"),
        "{out}"
    );
    let missing = home.base.join("missing.json");
    let args = ["work", "standup", "--rows", missing.to_str().unwrap()];
    let (code, out, err) = home.run_with(MONDAY, &zone, &args);
    assert_eq!(code, 2, "{out}{err}");
    assert!(
        out.starts_with("error: [Errno 2] No such file or directory:"),
        "{out}"
    );
}
