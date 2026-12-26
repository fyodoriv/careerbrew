//! Recorded source collection, granted refresh and proxy selection.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;
use common::*;
use refresh::*;
use serde_json::json;

const PLAIN: (&str, &str) = (".plaintext", "");
const TASK: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- {id: t1, title: Sample, status: open, source: user}\n",
);
const COMMAND: (&str, &str) = (
    "work/sources.yaml",
    "sources:\n- {kind: command, run: sample}\n",
);
const GH: (&str, &str) = (
    "work/sources.yaml",
    "sources:\n- {kind: gh, author: synthetic}\n",
);
const GRANT: &[(&str,&str)] = &[
PLAIN,
("plugins.lock.json",r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#),
("plugins/demo/careerbrew-plugin.yaml","name: demo\nversion: '1'\npolicy:\n  agent_may_read_business: true\n"),
("work/projects.yaml","projects:\n  parser:\n    sources:\n    - {kind: tracker, ref: PAR-1, checked_at: null, status: ''}\n    tasks: []\n"),
];

#[test]
fn configured_sources() {
    strict("2026-11-30T09:00:00");
    type Files = &'static [(&'static str, &'static str)];
    let cases: [(&str, Files); 6] = [
        ("command", &[PLAIN, TASK, COMMAND]),
        ("gh", &[PLAIN, TASK, GH]),
        ("first", &[PLAIN, GH]),
        ("empty", &[PLAIN, COMMAND]),
        ("grant", GRANT),
        (
            "approved",
            &[
                PLAIN,
                (
                    "plugins.lock.json",
                    r#"{"plugins":{"demo":{"name":"demo","origin":"plugin:demo","exec_allowed":true,"tree_sha256":"0"}}}"#,
                ),
                (
                    "plugins/demo/careerbrew-plugin.yaml",
                    "name: demo\nversion: '1'\nprovides:\n  evidence_sources: evidence.yaml\n",
                ),
                (
                    "plugins/demo/evidence.yaml",
                    "sources:\n- kind: command\n  run: /bin/cat rows.jsonl\n",
                ),
                (
                    "plugins/demo/rows.jsonl",
                    "{\"id\":\"sample\",\"title\":\"Review\",\"at\":\"2026-11-30T08:00:00Z\"}\n",
                ),
            ],
        ),
    ];
    for (id, files) in cases {
        let mut h = home(
            Setup {
                id,
                cli: &[&["init"]],
                files,
            },
            false,
        );
        native_checkout(&mut h);
        fake_tools(
            &mut h,
            &[(
                "gh",
                r#"echo '[{"number":41,"title":"Sample","url":"https://github.com/example/shop/pull/41","createdAt":"2026-11-30T08:00:00Z","isDraft":false,"state":"open","repository":{"nameWithOwner":"example/shop"}}]'"#,
            )],
        );
        for args in [
            &["start", "--no-watch", "--no-web"][..],
            &["day", "watch", "once"],
        ] {
            restore(&h);
            let start = oracle::start(&h, args);
            let key = format!("{id}/{}", args[0]);
            let want = oracle::answer(&key, json!([start]), || {
                oracle::result(&run(&h, args, &Side::Python, false))
            });
            if !oracle::recording() {
                let got = run(&h, args, &Side::Native, false);
                assert_eq!(oracle::result(&got), want, "{key}");
            }
        }
    }
}

#[test]
fn proxy_routes() {
    strict("2026-11-30T09:00:00");
    const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
    const OUTLOOK: (&str,&str)=("work/connectors.yaml","connectors:\n- {kind: outlook, token: 'env:SAMPLE_TOKEN', auth: device, client_id: demo}\n");
    const LINK: (&str,&str)=("work/projects.yaml","projects:\n  sample:\n    sources:\n    - {kind: url, ref: 'http://pages.example.net/plan'}\n");
    for (id, input) in [("outlook", OUTLOOK), ("nested", LINK)] {
        let mut h = home(
            Setup {
                id,
                cli: if id == "nested" {
                    &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]]
                } else {
                    &[]
                },
                files: Box::leak(vec![PLAIN, SETTINGS, input].into_boxed_slice()),
            },
            false,
        );
        oracle::checkup_fixture(&mut h);
        with_env(&mut h, "http_proxy", "https://proxy.example.net");
        with_env(&mut h, "HTTPS_PROXY", "http://127.0.0.1:1");
        with_env(&mut h, "SAMPLE_TOKEN", "sample");
        let args = &["checkup"];
        let want = oracle::answer(id, json!([oracle::start(&h, args)]), || {
            oracle::result(&observe(&h, args, &Side::Python))
        });
        // Record the device flow's source error before switching its transport.
        if id == "outlook" {
            assert!(want["stdout"]
                .as_str()
                .unwrap()
                .contains("1 source error(s)"));
            continue;
        }
        if !oracle::recording() {
            let got = observe(&h, args, &Side::Native);
            if repo().join("web/dist/index.html").is_file() {
                oracle::checkup_report(&want, &got, id);
            } else {
                assert_eq!(oracle::result(&got), want, "{id}");
            }
        }
    }
}
