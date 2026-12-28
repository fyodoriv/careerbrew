//! rust-29b: the connector sources of the usual `work collect` ("work.collect")
//! run natively. Each case compares the native run with Python in a
//! synthetic home: recorded HTTP answers in a temp folder that
//! `CAREERBREW_HTTP_FIXTURES` names, and secrets from a synthetic variable,
//! a fake `security` (the Keychain) or a fake `op` (1Password).
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, prepare_setup};

use common::*;

const NOW: &str = "2026-11-20T09:00:00";
/// Run pages off: the evidence and source error lines.
const LINES: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
/// Run pages on.
const PAGES: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PLAIN: (&str, &str) = (".plaintext", "");

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

/// Writes recorded answers (`<host>/<path key>.json`) into a temp folder
/// and points every side at it.
fn fixtures(h: &mut Home, files: &[(&str, &str)]) {
    let dir = h._dir.path().join("fixtures");
    for (rel, text) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    with_env(h, "CAREERBREW_HTTP_FIXTURES", dir.to_str().unwrap());
}

fn no_python(h: &mut Home) {
    with_env(h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
}

const COLLECT: [&str; 2] = ["work", "collect"];

const GITHUB: (&str, &str) = (
    "work/connectors.yaml",
    "connectors:\n- kind: github\n  token: env:SYNTH_GH_TOKEN\n  user: synth-user\n",
);

const GH_SEARCH: &str = r#"{"items": [
 {"id": 101, "title": "fix(api): Design review of latency", "created_at": "2026-11-18T10:00:00Z",
  "html_url": "https://github.example.test/synth/repo/pull/7", "draft": false, "state": "closed",
  "pull_request": {"merged_at": "2026-11-19T10:00:00Z"},
  "repository_url": "https://api.github.com/repos/synth/repo", "number": 7},
 {"id": 102, "title": "docs: synthetic notes", "created_at": "2026-11-19T10:00:00Z", "draft": true,
  "state": "open", "pull_request": {"merged_at": null},
  "repository_url": "https://api.github.com/repos/synth/repo", "number": 8},
 {"id": 103, "title": "chore: no repository", "created_at": "2026-11-19T11:00:00Z", "state": "open"}
]}"#;

fn github_fixtures(h: &mut Home) {
    fixtures(
        h,
        &[
            ("api.github.com/search_issues.json", GH_SEARCH),
            (
                "api.github.com/repos_synth_repo_pulls_7_reviews.json",
                r#"[{"user": {"login": "synth-user"}, "submitted_at": "2026-11-20T08:00:00Z"}]"#,
            ),
            (
                "api.github.com/repos_synth_repo_pulls_8_reviews.json",
                r#"[{"user": {"login": "someone-else"}, "submitted_at": "2026-11-20T08:00:00Z"}, {"user": null}]"#,
            ),
        ],
    );
}

/// GitHub pull requests and today's reviews, with an `env:` token; then the
/// same run again, which adds nothing new.
#[test]
fn github_with_an_env_token() {
    strict(NOW);
    let mut h = home("rust29b-github", &[LINES, PLAIN, GITHUB]);
    github_fixtures(&mut h);
    with_env(&mut h, "SYNTH_GH_TOKEN", "synthetic-token");
    assert_same(&h, &COLLECT, true, "github");
    let mut h = home("rust29b-github-page", &[PAGES, PLAIN, GITHUB]);
    github_fixtures(&mut h);
    with_env(&mut h, "SYNTH_GH_TOKEN", "synthetic-token");
    assert_same(&h, &COLLECT, true, "github with a run page");
}

/// The source errors Python records: a secret that does not resolve (and
/// its `secret.missing` row), a literal token, a missing field, a missing
/// recorded answer and an HTTP error.
#[test]
fn connector_errors_are_source_errors() {
    strict(NOW);
    const MANY: (&str, &str) = (
        "work/connectors.yaml",
        "connectors:\n\
         - kind: github\n  token: env:SYNTH_UNSET_TOKEN\n  user: synth-user\n\
         - kind: zoom\n  token: synthetic-literal\n\
         - kind: gdocs\n\
         - kind: jira\n  base_url: https://synth.atlassian.example.test/\n  token: env:SYNTH_TOKEN\n\
         - kind: zoom\n  token: env:SYNTH_TOKEN\n\
         - kind: gdocs\n  token: env:SYNTH_TOKEN\n",
    );
    for (id, settings) in [("rust29b-errors", LINES), ("rust29b-errors-page", PAGES)] {
        let files: &'static [(&str, &str)] = Box::leak(Box::new([settings, PLAIN, MANY]));
        let mut h = home(id, files);
        fixtures(
            &mut h,
            &[
                (
                    "synth.atlassian.example.test/rest_api_3_myself.json",
                    r#"{"__status": 401}"#,
                ),
                (
                    "www.googleapis.com/drive_v3_files.json",
                    r#"{"__status": 503}"#,
                ),
            ],
        );
        with_env(&mut h, "SYNTH_TOKEN", "synthetic-token");
        assert_same(&h, &COLLECT, true, id);
    }
}

/// Jira with a Keychain token (a fake `security`), pages of issues and an
/// HTTP error on the search; 1Password (a fake `op`) for Zoom, and an `op`
/// that fails.
#[test]
fn jira_keychain_and_zoom_1password() {
    strict(NOW);
    const JIRA: (&str, &str) = (
        "work/connectors.yaml",
        "connectors:\n\
         - kind: jira\n  base_url: https://synth.atlassian.example.test\n  token: keychain:synth-jira\n  email: synth@example.test\n\
         - kind: zoom\n  token: op://Synth/zoom/token\n  days: 30\n",
    );
    let search = r#"{"issues": [
      {"key": "SYN-1", "fields": {"summary": "Fix the synthetic incident", "resolutiondate": "2026-11-18T10:00:00.000+0000", "issuetype": {"name": "Bug"}}},
      {"key": "SYN-2", "fields": {"summary": "Migrate the synthetic store", "issuetype": {"name": "Epic"}}},
      {"key": "SYN-3", "fields": {"issuetype": null}}
    ], "isLast": true}"#;
    let zoom = r#"{"meetings": [
      {"uuid": "z1==", "topic": "Architecture review", "start_time": "2026-11-18T15:00:00Z"},
      {"uuid": 42, "topic": "Synth 1:1", "start_time": "2026-11-19T15:00:00Z"},
      {"uuid": "z3"}
    ]}"#;
    let mut h = home("rust29b-jira", &[LINES, PLAIN, JIRA]);
    fixtures(
        &mut h,
        &[
            (
                "synth.atlassian.example.test/rest_api_3_myself.json",
                r#"{"accountId": "synth"}"#,
            ),
            (
                "synth.atlassian.example.test/rest_api_3_search_jql.json",
                search,
            ),
            ("api.zoom.us/v2_users_me_meetings.json", zoom),
        ],
    );
    fake_tools(
        &mut h,
        &[
            ("security", "echo synthetic-keychain-token"),
            ("op", "printf '  synthetic-op-token \\r\\n'"),
        ],
    );
    with_env(&mut h, "USER", "synth-user");
    assert_same(&h, &COLLECT, true, "jira and zoom");
    no_python(&mut h);
    assert_same(&h, &COLLECT, true, "jira and zoom without python");

    // The tools fail: both secrets are missing.
    let mut h = home("rust29b-jira-missing", &[LINES, PLAIN, JIRA]);
    fake_tools(
        &mut h,
        &[("security", "exit 44"), ("op", "echo token\nexit 1")],
    );
    with_env(&mut h, "LOGNAME", "synth-user");
    assert_same(&h, &COLLECT, true, "secrets missing");

    // A search error after the token is proven.
    let mut h = home("rust29b-jira-search", &[LINES, PLAIN, JIRA]);
    fixtures(
        &mut h,
        &[
            (
                "synth.atlassian.example.test/rest_api_3_myself.json",
                r#"{"accountId": "synth"}"#,
            ),
            (
                "synth.atlassian.example.test/rest_api_3_search_jql.json",
                r#"{"__status": 400}"#,
            ),
        ],
    );
    fake_tools(
        &mut h,
        &[
            ("security", "echo synthetic-keychain-token"),
            ("op", "exit 1"),
        ],
    );
    with_env(&mut h, "USER", "synth-user");
    assert_same(&h, &COLLECT, true, "jira search error");
}

/// Slack recognition, Google Docs and Outlook meetings (a stored token).
#[test]
fn slack_gdocs_and_outlook() {
    strict(NOW);
    const MIX: (&str, &str) = (
        "work/connectors.yaml",
        "connectors:\n\
         - kind: slack\n  token: env:SYNTH_TOKEN\n\
         - kind: gdocs\n  token: env:SYNTH_TOKEN\n  days: 90\n\
         - kind: outlook\n  token: env:SYNTH_TOKEN\n",
    );
    let slack = r#"{"ok": true, "messages": {"matches": [
      {"ts": "1763542800.123456", "channel": {"id": "C1", "name": "team-synth"}, "user": "U2",
       "permalink": "https://synth.slack.example.test/archives/C1/p1763542800123456?thread_ts=1763542700.000100",
       "text": "thanks <@U1> for the design review"},
      {"ts": "1763542900.9999996", "channel": {"id": "D1", "is_im": true}, "text": "kudos"},
      {"ts": 1763543000, "username": "synth-bot", "bot_id": "B1"}
    ]}}"#;
    let gdocs = r#"{"files": [
      {"id": "d1", "name": "Synthetic RFC: storage", "createdTime": "2026-10-01T10:00:00Z", "webViewLink": "https://docs.example.test/d1"},
      {"id": "d2", "name": "Incident postmortem draft"},
      {"id": "d3", "name": "Team notes", "createdTime": "2026-10-03T10:00:00Z"}
    ]}"#;
    let outlook = r#"{"value": [
      {"id": "e1", "subject": "Design review: synth", "start": {"dateTime": "2026-11-18T15:00:00.0000000"}, "isOrganizer": true},
      {"id": "e2", "subject": "", "start": {"dateTime": "2026-11-18T16:00:00.0000000"}, "isOrganizer": true, "sensitivity": "normal"},
      {"subject": "Mentor chat", "start": {"dateTime": "2026-11-19T09:00:00"}, "isOrganizer": true},
      {"id": "e4", "subject": "Private", "isOrganizer": true, "sensitivity": "private"},
      {"id": "e5", "subject": "Cancelled", "isOrganizer": true, "isCancelled": true},
      {"id": "e6", "subject": "Someone else's", "isOrganizer": false}
    ]}"#;
    let mut h = home("rust29b-mix", &[LINES, PLAIN, MIX]);
    fixtures(
        &mut h,
        &[
            ("slack.com/api_search.messages.json", slack),
            ("www.googleapis.com/drive_v3_files.json", gdocs),
            ("graph.microsoft.com/v1.0_me_calendarView.json", outlook),
        ],
    );
    with_env(&mut h, "SYNTH_TOKEN", "synthetic-token");
    assert_same(&h, &COLLECT, true, "slack gdocs outlook");
    no_python(&mut h);
    assert_same(&h, &COLLECT, true, "slack gdocs outlook without python");
    // The pinned answer above checks the entire evidence file. A successful
    // refresh must save the same Slack rows, even when run from start (#2167).
    let evidence = std::fs::read_to_string(h.data.join("work/evidence.jsonl")).unwrap();
    let expected: Vec<_> = evidence
        .lines()
        .filter(|line| serde_json::from_str::<serde_json::Value>(line).unwrap()["kind"] == "slack")
        .collect();
    assert_eq!(expected.len(), 3);
    let mut refresh = home("seeded-slack", &[
        LINES, PLAIN,
        ("work/tasks.yaml", "tasks:\n- id: t1\n  title: Write a note\n  status: open\n  impact: 3\n  est: 1\n  source: user\n"),
        ("work/connectors.yaml", "connectors:\n- kind: slack\n  token: env:SYNTH_TOKEN\n"),
    ]);
    native_checkout(&mut refresh);
    no_python(&mut refresh);
    with_env(&mut refresh, "CAREERBREW_NOTIFY", "off");
    with_env(&mut refresh, "SYNTH_TOKEN", "synthetic-token");
    fixtures(
        &mut refresh,
        &[("slack.com/api_search.messages.json", slack)],
    );
    for args in [
        ["start", "--no-watch", "--no-web"],
        ["day", "watch", "once"],
    ] {
        let got = observe(&refresh, &args, &Side::Native);
        assert_eq!(got.code, Some(0), "{args:?}: {got:?}");
        assert!(got.events.iter().any(|row| row.contains("day.cycle")));
        let saved = std::fs::read_to_string(refresh.data.join("work/evidence.jsonl")).unwrap();
        assert_eq!(saved.lines().collect::<Vec<_>>(), expected, "{args:?}");
    }

    // Slack says no.
    const SLACK: (&str, &str) = (
        "work/connectors.yaml",
        "connectors:\n- kind: slack\n  token: env:SYNTH_TOKEN\n  query: synth\n",
    );
    let mut h = home("rust29b-slack-error", &[LINES, PLAIN, SLACK]);
    fixtures(
        &mut h,
        &[(
            "slack.com/api_search.messages.json",
            r#"{"ok": false, "error": "missing_scope"}"#,
        )],
    );
    with_env(&mut h, "SYNTH_TOKEN", "synthetic-token");
    assert_same(&h, &COLLECT, true, "slack error");
    let mut h = home("rust29b-slack-no-ts", &[LINES, PLAIN, SLACK]);
    fixtures(
        &mut h,
        &[(
            "slack.com/api_search.messages.json",
            r#"{"ok": true, "messages": {"matches": [{"channel": {"name": "x"}}]}}"#,
        )],
    );
    with_env(&mut h, "SYNTH_TOKEN", "synthetic-token");
    assert_same(&h, &COLLECT, true, "slack message with no ts");
}

const PAGERDUTY: (&str, &str) = (
    "work/connectors.yaml",
    "connectors:\n- kind: pagerduty\n  token: env:SYNTH_TOKEN\n  days: 0\n  feed_days: 3\n",
);

/// PagerDuty pages you acknowledged or resolved become evidence by the
/// built-in feed rules; an account token is a source error.
#[test]
fn pagerduty_pages_you_handled() {
    strict(NOW);
    let entries = r#"{"log_entries": [
      {"id": "L1", "type": "acknowledge_log_entry", "agent": {"id": "PSYNTH1"}, "created_at": "2026-11-19T10:00:00Z",
       "incident": {"id": "I1", "summary": "Synthetic latency incident", "html_url": "https://synth.pagerduty.example.test/incidents/I1"}},
      {"id": "L2", "type": "resolve_log_entry", "agent": {"id": "PSYNTH1"}, "created_at": "2026-11-19T12:30:00.250+02:00",
       "incident": {"id": "I1", "summary": "Synthetic   latency\nincident"}},
      {"id": "L3", "type": "notify_log_entry", "agent": {"id": "PSYNTH1"}},
      {"id": "L4", "type": "acknowledge_log_entry", "agent": {"id": "OTHER"}}
    ], "more": false}"#;
    let mut h = home("rust29b-pagerduty", &[LINES, PLAIN, PAGERDUTY]);
    fixtures(
        &mut h,
        &[
            (
                "api.pagerduty.com/users_me.json",
                r#"{"user": {"id": "PSYNTH1"}}"#,
            ),
            ("api.pagerduty.com/users_PSYNTH1_log_entries.json", entries),
        ],
    );
    with_env(&mut h, "SYNTH_TOKEN", "synthetic-token");
    assert_same(&h, &COLLECT, true, "pagerduty");
    no_python(&mut h);
    assert_same(&h, &COLLECT, true, "pagerduty without python");

    let mut h = home("rust29b-pagerduty-account", &[LINES, PLAIN, PAGERDUTY]);
    fixtures(
        &mut h,
        &[("api.pagerduty.com/users_me.json", r#"{"user": null}"#)],
    );
    with_env(&mut h, "SYNTH_TOKEN", "synthetic-token");
    assert_same(&h, &COLLECT, true, "pagerduty account token");

    let mut h = home("rust29b-pagerduty-no-at", &[LINES, PLAIN, PAGERDUTY]);
    fixtures(
        &mut h,
        &[
            (
                "api.pagerduty.com/users_me.json",
                r#"{"user": {"id": "PSYNTH1"}}"#,
            ),
            (
                "api.pagerduty.com/users_PSYNTH1_log_entries.json",
                r#"{"log_entries": [{"id": "L9", "type": "resolve_log_entry", "agent": {"id": "PSYNTH1"}}]}"#,
            ),
        ],
    );
    with_env(&mut h, "SYNTH_TOKEN", "synthetic-token");
    assert_same(&h, &COLLECT, true, "pagerduty entry with no time");
}

/// Both once stayed with Python and now run natively: an Outlook device
/// sign-in, and Slack or PagerDuty with the owner's feed rules.
#[test]
fn device_sign_in_and_feed_rules_run_natively() {
    strict(NOW);
    const DEVICE: (&str, &str) = (
        "work/connectors.yaml",
        "connectors:\n- kind: outlook\n  token: env:SYNTH_TOKEN\n  auth: device\n",
    );
    let mut h = home("rust29b-device", &[LINES, PLAIN, DEVICE]);
    with_env(&mut h, "SYNTH_TOKEN", "synthetic-token");
    assert_same(&h, &COLLECT, true, "device sign-in");

    const RULES: (&str, &str) = ("work/feed-rules.yaml", "rules: []\n");
    let mut h = home("rust29b-rules", &[LINES, PLAIN, PAGERDUTY, RULES]);
    fixtures(
        &mut h,
        &[("api.pagerduty.com/users_me.json", r#"{"user": null}"#)],
    );
    with_env(&mut h, "SYNTH_TOKEN", "synthetic-token");
    assert_same(&h, &COLLECT, true, "feed rules");
}

#[test]
fn outlook_device_refresh_collects_calendar_evidence() {
    strict(NOW);
    let mut h = home(
        "rust29b-device-refresh",
        &[
            LINES,
            PLAIN,
            ("work/connectors.yaml", "connectors: [{kind: outlook, auth: device, client_id: demo-client, token: 'env:SYNTH_TOKEN'}]\n"),
        ],
    );
    with_env(&mut h, "SYNTH_TOKEN", "synthetic-refresh-value");
    fixtures(
        &mut h,
        &[
            (
                "login.microsoftonline.com/organizations_oauth2_v2.0_token.json",
                r#"{"access_token":"synthetic-access-value","expires_in":3600}"#,
            ),
            (
                "graph.microsoft.com/v1.0_me_calendarView.json",
                r#"{"value":[{"id":"meeting-demo","subject":"Synthetic review","start":{"dateTime":"2026-11-19T10:00:00Z"},"isOrganizer":true}]}"#,
            ),
        ],
    );
    let got = observe(&h, &COLLECT, &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    assert!(got
        .events
        .iter()
        .any(|row| row.contains("connector.run") && row.contains("outlook")));
    let evidence = std::fs::read_to_string(h.data.join("work/evidence.jsonl")).unwrap();
    assert!(evidence.contains("meeting-demo"));
    assert!(!evidence.contains("synthetic-access-value"));
}

/// A team roster the feed reads cleanly changes no Slack or PagerDuty
/// evidence: it only turns a `noise` triage into `fyi`. One `team.load`
/// cannot read stays with Python.
#[test]
fn a_team_roster_keeps_slack_and_pagerduty_native() {
    strict(NOW);
    const BOTH: (&str, &str) = (
        "work/connectors.yaml",
        "connectors:\n\
         - kind: slack\n  token: env:SYNTH_TOKEN\n\
         - kind: pagerduty\n  token: env:SYNTH_TOKEN\n  days: 0\n  feed_days: 3\n",
    );
    const TEAM: (&str, &str) = (
        "work/team.yaml",
        "team:\n- name: Synth Mate\n  chat: U0SYNTH\n  login: synth-mate\n- name: Other Synth\n",
    );
    let slack = r#"{"ok": true, "messages": {"matches": [
      {"ts": "1763542800.123456", "channel": {"id": "C1", "name": "team-synth"}, "user": "U0SYNTH",
       "text": "thanks <@U0SYNTH> and Synth Mate for the review"}
    ]}}"#;
    let entries = r#"{"log_entries": [
      {"id": "L1", "type": "acknowledge_log_entry", "agent": {"id": "PSYNTH1"}, "created_at": "2026-11-19T10:00:00Z",
       "incident": {"id": "I1", "summary": "Synth Mate paged about latency"}}
    ], "more": false}"#;
    let answers = [
        ("slack.com/api_search.messages.json", slack),
        (
            "api.pagerduty.com/users_me.json",
            r#"{"user": {"id": "PSYNTH1"}}"#,
        ),
        ("api.pagerduty.com/users_PSYNTH1_log_entries.json", entries),
    ];
    let mut h = home("rust29b-team", &[LINES, PLAIN, BOTH, TEAM]);
    fixtures(&mut h, &answers);
    with_env(&mut h, "SYNTH_TOKEN", "synthetic-token");
    assert_same(&h, &COLLECT, true, "slack and pagerduty with a roster");
    no_python(&mut h);
    assert_same(&h, &COLLECT, true, "with a roster, without python");

    const BAD: (&str, &str) = ("work/team.yaml", "team: 5\n");
    let mut h = home("rust29b-team-bad", &[LINES, PLAIN, BOTH, BAD]);
    fixtures(&mut h, &answers);
    with_env(&mut h, "SYNTH_TOKEN", "synthetic-token");
    assert_same(&h, &COLLECT, false, "a roster team.load cannot read");
}

/// A fixtures folder named in an odd form no longer stops a run with no
/// connector: only a connector reads it.
#[test]
fn an_odd_fixtures_folder_leaves_other_sources_native() {
    strict(NOW);
    const COMMAND: (&str, &str) = ("work/sources.yaml", "sources:\n- kind: command\n");
    let mut h = home("rust29b-odd-fixtures", &[LINES, PLAIN, COMMAND]);
    with_env(&mut h, "CAREERBREW_HTTP_FIXTURES", "relative/fixtures");
    assert_same(&h, &COLLECT, true, "command source with relative fixtures");
}

// ---------- the real network path: a local HTTP server ----------

/// One answer of the local server: the status line text, extra header
/// lines and the body.
struct Reply {
    status: &'static str,
    extra: String,
    body: String,
}

fn reply(status: &'static str, body: &str) -> Reply {
    Reply {
        status,
        extra: String::new(),
        body: body.to_owned(),
    }
}

/// Serves plain HTTP on 127.0.0.1 (Python's `check_host` allows local
/// hosts) until the test process ends. `answer` gets the request path
/// (no query) and its `Accept` header. Returns the base URL.
fn server<F>(answer: F) -> String
where
    F: Fn(&str, &str) -> Reply + Send + 'static,
{
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                continue;
            };
            let Ok(clone) = stream.try_clone() else {
                continue;
            };
            let mut reader = BufReader::new(clone);
            let mut first = String::new();
            if reader.read_line(&mut first).is_err() {
                continue;
            }
            let target = first.split_whitespace().nth(1).unwrap_or("").to_owned();
            let path = target.split('?').next().unwrap_or("").to_owned();
            let mut accept = String::new();
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let line = line.trim_end();
                if line.is_empty() {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    if name.eq_ignore_ascii_case("accept") {
                        value.trim().clone_into(&mut accept);
                    }
                }
            }
            let Reply {
                status,
                extra,
                body,
            } = answer(&path, &accept);
            let text = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(text.as_bytes());
            let _ = stream.flush();
        }
    });
    format!("http://127.0.0.1:{port}")
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// A home whose connectors file is `connectors` (built at runtime with the
/// server's URL) and whose token is a synthetic variable. No
/// `CAREERBREW_HTTP_FIXTURES`: every side makes real requests.
fn net_home(id: &'static str, connectors: String) -> Home {
    let base = connectors
        .split_whitespace()
        .find(|s| s.starts_with("http://127.0.0.1:"))
        .unwrap()
        .split('/')
        .take(3)
        .collect::<Vec<_>>()
        .join("/");
    let files: &'static [(&'static str, &'static str)] = Box::leak(Box::new([
        LINES,
        PLAIN,
        ("work/connectors.yaml", leak(connectors)),
    ]));
    let mut h = home(id, files);
    h.aliases.push((base, "<server>"));
    with_env(&mut h, "SYNTH_TOKEN", "synthetic-token");
    h
}

const PR_SEARCH: &str = r#"{"items": [
 {"id": 201, "title": "feat: synthetic local server", "created_at": "2026-11-18T10:00:00Z",
  "html_url": "https://github.example.test/synth/repo/pull/9", "draft": false, "state": "closed",
  "pull_request": {"merged_at": "2026-11-19T10:00:00Z"}}
]}"#;

fn github_at(base: &str) -> String {
    format!("connectors:\n- kind: github\n  api: {base}\n  token: env:SYNTH_TOKEN\n  user: synth-user\n")
}

/// A 200 JSON answer over the real client: served natively, alone too.
#[test]
fn network_json_answer_is_native() {
    strict(NOW);
    let base = server(|path, _| match path {
        "/search/issues" => reply("200 OK", PR_SEARCH),
        _ => reply("404 Not Found", "{}"),
    });
    let mut h = net_home("rust29b-net-ok", github_at(&base));
    assert_same(&h, &COLLECT, true, "network json");
    no_python(&mut h);
    assert_same(&h, &COLLECT, true, "network json without python");
}

/// A 401 and a 404 with their reason phrases are the source errors
/// `HTTP Error <code>: <reason>`, as urllib prints them.
#[test]
fn network_http_errors_are_source_errors() {
    strict(NOW);
    let base = server(|path, _| match path {
        "/search/issues" => reply("401 Unauthorized", r#"{"message": "Bad credentials"}"#),
        "/me/calendarView" => reply("404 Not Found", r#"{"error": "synthetic"}"#),
        _ => reply("500 Internal Server Error", "{}"),
    });
    let mut h = net_home(
        "rust29b-net-errors",
        format!(
            "{}- kind: outlook\n  api: {base}\n  token: env:SYNTH_TOKEN\n",
            github_at(&base)
        ),
    );
    assert_same(&h, &COLLECT, true, "network 401 and 404");
    no_python(&mut h);
    assert_same(&h, &COLLECT, true, "network 401 and 404 without python");
}

/// PagerDuty's own `Accept` header replaces the JSON default: the server
/// answers 406 to any other, so a wrong header shows as a source error
/// Python does not record.
#[test]
fn network_pagerduty_sends_its_accept_header() {
    strict(NOW);
    let base = server(|path, accept| {
        if accept != "application/vnd.pagerduty+json;version=2" {
            return reply("406 Not Acceptable", "{}");
        }
        match path {
            "/users/me" => reply("200 OK", r#"{"user": {"id": "PSYNTH1"}}"#),
            "/users/PSYNTH1/log_entries" => reply(
                "200 OK",
                r#"{"log_entries": [{"id": "L1", "type": "resolve_log_entry", "agent": {"id": "PSYNTH1"},
                  "created_at": "2026-11-19T10:00:00Z", "incident": {"id": "I1", "summary": "Synthetic page"}}],
                  "more": false}"#,
            ),
            _ => reply("404 Not Found", "{}"),
        }
    });
    let mut h = net_home(
        "rust29b-net-pagerduty",
        format!(
            "connectors:\n- kind: pagerduty\n  api: {base}\n  token: env:SYNTH_TOKEN\n  days: 0\n  feed_days: 3\n"
        ),
    );
    assert_same(&h, &COLLECT, true, "network pagerduty");
    no_python(&mut h);
    assert_same(&h, &COLLECT, true, "network pagerduty without python");
}

/// A proxy variable stays with Python (urllib uses it). A 200 that is not
/// JSON is recorded with Python's own parse error.
///
/// Intentional difference (#3060): urllib follows a redirect. The native run
/// follows none and gives that source one error line.
#[test]
fn network_redirect_proxy_and_non_json_stay_with_python() {
    strict(NOW);
    let base = server(|path, _| match path {
        "/search/issues" => Reply {
            status: "301 Moved Permanently",
            extra: "Location: /moved/search/issues\r\n".to_owned(),
            body: "{}".to_owned(),
        },
        "/moved/search/issues" | "/ok/search/issues" => reply("200 OK", PR_SEARCH),
        "/text/search/issues" => reply("200 OK", "<html>synthetic</html>"),
        _ => reply("404 Not Found", "{}"),
    });
    let h = net_home("rust29b-net-redirect", github_at(&base));
    if oracle::recording() {
        assert_same(&h, &COLLECT, false, "network redirect");
    } else {
        let case = oracle::replay_case(&h, &COLLECT, "network redirect");
        assert_eq!(case["python"]["code"], 0, "Python followed it");
        let got = observe(&h, &COLLECT, &Side::Native);
        assert_eq!(got.code, Some(1), "{got:?}");
        let line = "<urlopen error a redirect was not followed (HTTP 301)>";
        assert!(got.stdout.contains(line), "{got:?}");
    }

    let mut h = net_home("rust29b-net-proxy", github_at(&format!("{base}/ok")));
    // The URL is plain HTTP, so urllib skips this HTTPS proxy and connects
    // directly; the native side still refuses any proxy variable.
    with_env(&mut h, "https_proxy", "http://127.0.0.1:9");
    assert_same(&h, &COLLECT, false, "network proxy variable");

    let h = net_home("rust29b-net-text", github_at(&format!("{base}/text")));
    assert_same(&h, &COLLECT, true, "network non-json");
}

const LOCK: (&str, &str) = (
    "plugins.lock.json",
    r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
);
const PLUGIN: &str = "plugins/demo/careerbrew-plugin.yaml";
const JIRA_ENV: (&str, &str) = (
    "work/connectors.yaml",
    "connectors:\n- kind: jira\n  base_url: https://jira.example.com\n  email: synth@example.test\n  token: env:SYNTH_GH_TOKEN\n",
);
const JIRA_KEYCHAIN: (&str, &str) = (
    "work/connectors.yaml",
    "connectors:\n- kind: jira\n  base_url: https://jira.example.com\n  email: synth@example.test\n  token: keychain:synth-jira\n",
);

/// A home with one installed plugin whose policy is `policy`.
fn policed(id: &'static str, policy: &str, connectors: (&'static str, &'static str)) -> Home {
    let manifest = format!("name: demo\nversion: \"1\"\npolicy:\n{policy}");
    let files: &'static [(&str, &str)] = Box::leak(Box::new([
        LINES,
        PLAIN,
        LOCK,
        (PLUGIN, &*manifest.leak()),
        connectors,
    ]));
    let mut h = home(id, files);
    github_fixtures(&mut h);
    with_env(&mut h, "SYNTH_GH_TOKEN", "synthetic-token");
    h
}

/// #2133: the plugin policy `secret_backends` stops the token read and
/// `allowed_hosts` stops the request; each is a source error, as in Python.
#[test]
fn plugin_policy_limits_stop_the_token_read_and_the_request() {
    strict(NOW);
    for (id, policy, connectors) in [
        (
            "policy-env-refused",
            "  secret_backends: [keychain, op]\n",
            JIRA_ENV,
        ),
        (
            "policy-keychain-refused",
            "  secret_backends: [env]\n",
            JIRA_KEYCHAIN,
        ),
        (
            "policy-github-host",
            "  allowed_hosts: [jira.example.com]\n",
            GITHUB,
        ),
        (
            "policy-jira-host",
            "  allowed_hosts: [api.github.com]\n",
            JIRA_ENV,
        ),
        (
            "policy-allowed",
            "  allowed_hosts: [github.com]\n  secret_backends: [env]\n",
            GITHUB,
        ),
    ] {
        let h = policed(id, policy, connectors);
        assert_same(&h, &COLLECT, true, id);
    }
}

/// #2133: the project source report reads its token through the same
/// `secret_backends` check and prints Python's sentence for a refused one.
#[test]
fn a_project_read_checks_the_secret_backend() {
    strict(NOW);
    const PROJECT: (&str, &str) = (
        "work/projects.yaml",
        "projects:\n  alpha:\n    sources:\n    - {kind: tracker, ref: ABC-1, checked_at: '2026-11-18T12:00:00+00:00'}\n",
    );
    let mut h = prepare_setup(&Setup {
        id: "policy-project-read",
        cli: &[],
        files: &[
            LINES,
            PLAIN,
            LOCK,
            (
                PLUGIN,
                "name: demo\nversion: \"1\"\npolicy:\n  agent_may_read_business: true\n  secret_backends: [keychain]\n",
            ),
            PROJECT,
            JIRA_ENV,
        ],
    });
    // With the issue answer a reader that skips the check prints a result.
    fixtures(
        &mut h,
        &[(
            "jira.example.com/rest_api_3_issue_ABC-1.json",
            r#"{"key": "ABC-1", "fields": {"summary": "Synthetic issue", "status": {"name": "Done"}, "updated": "2026-11-19T10:00:00.000+0000"}}"#,
        )],
    );
    with_env(&mut h, "SYNTH_GH_TOKEN", "synthetic-token");
    assert_same(
        &h,
        &["work", "project", "check", "alpha", "ABC-1", "--since"],
        true,
        "a refused backend",
    );
}

/// #2133: with no recorded answers, the host check still comes before the
/// request. A check that only guards the recorded answers would try the
/// network here and hand the run to Python.
#[test]
fn a_refused_host_is_never_requested() {
    strict(NOW);
    const JIRA_INVALID: (&str, &str) = (
        "work/connectors.yaml",
        "connectors:\n- kind: jira\n  base_url: https://jira.invalid\n  email: synth@example.test\n  token: env:SYNTH_GH_TOKEN\n",
    );
    let mut h = prepare_setup(&Setup {
        id: "policy-no-recorded-answers",
        cli: &[],
        files: &[
            LINES,
            PLAIN,
            LOCK,
            (
                PLUGIN,
                "name: demo\nversion: \"1\"\npolicy:\n  allowed_hosts: [api.github.com]\n",
            ),
            JIRA_INVALID,
        ],
    });
    with_env(&mut h, "SYNTH_GH_TOKEN", "synthetic-token");
    assert_same(&h, &COLLECT, true, "refused before the request");
}
