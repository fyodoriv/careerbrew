//! rust-29b: the connector sources of the usual `work collect` ("work.collect")
//! run natively. Each case compares the native run with Python in a
//! synthetic home: recorded HTTP answers in a temp folder that
//! `CAREERBREW_HTTP_FIXTURES` names, and secrets from a synthetic variable,
//! a fake `security` (the Keychain) or a fake `op` (1Password).
mod common;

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

/// Python keeps the runs this port does not read the same way: an Outlook
/// device sign-in, and Slack or PagerDuty with the owner's feed rules.
#[test]
fn device_sign_in_and_feed_rules_stay_with_python() {
    strict(NOW);
    const DEVICE: (&str, &str) = (
        "work/connectors.yaml",
        "connectors:\n- kind: outlook\n  token: env:SYNTH_TOKEN\n  auth: device\n",
    );
    let mut h = home("rust29b-device", &[LINES, PLAIN, DEVICE]);
    with_env(&mut h, "SYNTH_TOKEN", "synthetic-token");
    assert!(!assert_same(&h, &COLLECT, false, "device sign-in"));

    const RULES: (&str, &str) = ("work/feed-rules.yaml", "rules: []\n");
    let mut h = home("rust29b-rules", &[LINES, PLAIN, PAGERDUTY, RULES]);
    fixtures(
        &mut h,
        &[("api.pagerduty.com/users_me.json", r#"{"user": null}"#)],
    );
    with_env(&mut h, "SYNTH_TOKEN", "synthetic-token");
    assert!(!assert_same(&h, &COLLECT, false, "feed rules"));
}
