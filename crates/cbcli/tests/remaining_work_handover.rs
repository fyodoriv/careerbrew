//! Live comparisons for new work inputs. Recorded suites do not start Python.
mod common;

use common::{observe, strict, Setup, Side};
use std::fs;

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PLAIN: (&str, &str) = (".plaintext", "");
const CLAIM: &str = r#"{"claim":"Built a test suite!", "project":"Sample","date":"2026-11-19","status":"merged","role":"led","verdict":"pass","round":2}"#;
const LINK: &str = r#"{"claim":"Published a demo","url":"https://EXAMPLE.com/demo/#demo","fetched_at":"2026-11-20T08:45:01Z"}"#;

const SAVED_PM: (&str, &str) = ("day/pm-sent-2026-11-19.md", "Today\n- Ship the sample\n");
const RECEIPT: (&str, &str) = (
    "day/pm-sent-receipt-2026-11-19.json",
    r#"{"id":"slack:D291:123.456"}"#,
);
const BINDING: (&str, &str) = (
    "day/pm-sent-outcome-2026-11-19.json",
    r#"{"digest":"cc035c30bd53b844e0a737f8","revision":"0123456789abcdef0123456789abcdef"}"#,
);

#[test]
fn draft_fit_reads_a_home_relative_thread_with_a_fractional_timestamp() {
    strict(NOW);
    let home = common::prepare_step(
        &Setup {
            id: "draft-home-thread",
            cli: &[],
            files: &[(".plaintext", "")],
        },
        tempfile::tempdir().unwrap(),
        |home, _| {
            std::fs::write(
                home.home.join("thread.json"),
                r#"[{"ts":1234.25,"text":"Thanks for the synthetic review."}]"#,
            )
            .unwrap();
        },
    );
    let (seen, _) = common::compare_live(
        &home,
        &["draft", "fit", "--thread", "~/thread.json", "--json"],
        true,
        "home-relative thread with decimal timestamp",
    );
    assert_eq!(seen.code, Some(0));
    assert!(seen.stdout.contains("1234.25"));
}

#[test]
fn a_plugin_grant_shows_a_saved_draft_through_a_pipe() {
    strict(NOW);
    let home = common::prepare_step(
        &Setup {
            id: "draft-plugin-business-grant",
            cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
            files: &[(".plaintext", "")],
        },
        tempfile::tempdir().unwrap(),
        |home, setup| {
            common::python_setup(home, setup);
            std::fs::write(home.home.join("reply.txt"), "Synthetic draft reply.\n").unwrap();
            let done = common::python(
                home,
                &["draft", "replace", "chat:sample", "--file", "~/reply.txt"],
            )
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap();
            assert!(done.status.success(), "{done:?}");
        },
    );
    let (seen, _) = common::compare_live(
        &home,
        &["draft", "show", "chat:sample"],
        true,
        "plugin grants saved draft access",
    );
    assert!(seen.stdout.contains("Synthetic draft reply."));
}
#[test]
fn proof_yaml_and_home_cache_merge_with_the_existing_store() {
    strict("2026-11-20T09:00:00+00:00");
    let home = common::prepare_step(
        &Setup {
            id: "proof-yaml-cache",
            cli: &[],
            files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
        },
        tempfile::tempdir().unwrap(),
        |home, _| {
            let cache = home.home.join("cache");
            fs::create_dir(&cache).unwrap();
            fs::write(home.home.join("seed.json"), format!("[{CLAIM}]")).unwrap();
            let seed = common::python(home, &["work", "proofs", "save", "--file", "~/seed.json"])
                .env("CAREERBREW_NATIVE", "off")
                .output()
                .unwrap();
            assert!(seed.status.success(), "{seed:?}");
            fs::write(
                home.home.join("proofs.yaml"),
                "claims:\n- claim: Built a test suite!\n  project: Sample\n  date: '2026-11-19'\n  status: merged\n  role: led\n  verdict: pass\n  round: 2\n",
            )
            .unwrap();
            fs::write(cache.join("index.yaml"), format!("items: [{LINK}]\n")).unwrap();
            fs::write(cache.join("next.jsonl"), format!("{CLAIM}\n")).unwrap();
        },
    );
    common::assert_same(
        &home,
        &[
            "work",
            "proofs",
            "save",
            "--file",
            "~/proofs.yaml",
            "--json",
        ],
        true,
        "save YAML against existing proof",
    );
    common::assert_same(
        &home,
        &["work", "proofs", "import", "~/cache", "--json"],
        true,
        "import from a home-relative indexed cache",
    );
}
#[test]
fn project_import_updates_a_record_from_a_unicode_filename() {
    strict(NOW);
    let home = common::prepare_step(
        &Setup {
            id: "unicode-project-import-path",
            cli: &[&["work", "project", "add", "alpha"]],
            files: &[ZONE, PLAIN],
        },
        tempfile::tempdir().unwrap(),
        |home, setup| {
            common::python_setup(home, setup);
            std::fs::write(
                home.home.join("Projet résumé.csv"),
                "name,title,trackers\nalpha,Synthetic project,DEMO-1\n",
            )
            .unwrap();
        },
    );
    common::assert_same(
        &home,
        &["work", "project", "import", "~/Projet résumé.csv"],
        true,
        "update from a Unicode CSV filename",
    );
}

#[test]
fn promise_accept_creates_missing_lock_files_under_the_same_lock_order() {
    strict(NOW);
    const FILE: (&str, &str) = (
        "work/projects.yaml",
        "projects:
  sample:
    kind: promise
    promise:
      due: '2026-11-19'
      pm_observation:
        day: '2026-11-19'
        revision: 0123456789abcdef0123456789abcdef
        state: done
        due: ''
  next:
    kind: promise
    promise:
      due: '2026-11-19'
      pm_observation:
        day: '2026-11-19'
        revision: 0123456789abcdef0123456789abcdef
        state: moved
        due: '2026-11-20'
",
    );
    let without_locks = common::prepare_setup(&Setup {
        id: "confirmed-outcome-without-lock-files",
        cli: &[],
        files: &[(".plaintext", ""), FILE, SAVED_PM, RECEIPT, BINDING],
    });
    let listed = observe(
        &without_locks,
        &["work", "promise", "outcomes", "--json"],
        &Side::Python,
    );
    let outcomes: serde_json::Value = serde_json::from_str(&listed.stdout).unwrap();
    let proposal = outcomes["outcomes"][0]["id"].as_str().unwrap();
    let args = ["work", "promise", "accept", proposal, "--yes"];
    let want = common::observe_tty(&without_locks, &args, &Side::Python);
    assert_eq!(want.code, Some(0), "{want:?}");
    assert_eq!(
        common::observe_tty(&without_locks, &args, &Side::Native),
        want
    );
    assert_eq!(
        common::observe_tty(&without_locks, &args, &Side::Console),
        want
    );
}

#[test]
fn proof_save_accepts_a_yaml_list_on_standard_input() {
    strict(NOW);
    let home = common::prepare_setup(&Setup {
        id: "proof-from-stdin",
        cli: &[],
        files: &[PLAIN, ZONE],
    });
    let input = home.home.parent().unwrap().join("proof-input.yaml");
    fs::write(&input, concat!(
        "- claim: Reviewed a synthetic document\n",
        "- claim: Reviewed the café launch\n",
        "  window: 2026-11\n  co-owners: [Sample Colleague, Sample Colleague]\n",
        "  role: Co_Led\n  status: review\n  verdict: pass\n",
        "  url: https://example.com/demo/?tab=work#notes\n  fetched_at: '2026-11-20T08:45:01.250Z'\n",
        "  snapshot: {status: ok, score: [1, null]}\n",
    )).unwrap();
    // The input sits beside the data root. Restore the home before each child.
    let outside = home._dir.path().join("proof-input.yaml");
    fs::copy(input, &outside).unwrap();
    let args = ["work", "proofs", "save", "--file", "-", "--json"];
    let read = |side| {
        common::restore(&home);
        common::observe_configured(&home, &args, side, |cmd| {
            cmd.stdin(fs::File::open(&outside).unwrap());
        })
    };
    let expected = read(&Side::Python);
    assert_eq!(expected.code, Some(0), "{expected:?}");
    assert_eq!(read(&Side::Native), expected);
    assert_eq!(read(&Side::Console), expected);
}

#[test]
fn proof_import_accepts_an_index_with_a_separate_text_snapshot() {
    strict(NOW);
    let home = common::prepare_step(
        &Setup {
            id: "proof-index-attachment",
            cli: &[],
            files: &[PLAIN, ZONE],
        },
        tempfile::tempdir().unwrap(),
        |home, _| {
            let cache = home.home.join("cache");
            fs::create_dir(&cache).unwrap();
            fs::write(cache.join("source.txt"), "Matched synthetic source.\n").unwrap();
            fs::write(cache.join("index.yaml"),
                "proofs:\n- claim: Saved one synthetic proof\n  url: https://example.com/demo\n  files: [{file: source.txt, fetched_at: '2026-11-20T08:45:01+00:00'}]\n").unwrap();
        },
    );
    let (seen, _) = common::compare_live(
        &home,
        &["work", "proofs", "import", "~/cache", "--json"],
        true,
        "save a snapshot from a proof index",
    );
    assert_eq!(seen.code, Some(0));
    assert!(seen
        .files
        .iter()
        .any(|file| file.starts_with("work/proofs/snapshots/")));
}

#[test]
fn project_reads_and_absorbs_a_repository_through_a_configured_api() {
    strict(NOW);
    let provider = tempfile::tempdir().unwrap();
    let api = provider.path().join("github.example.com");
    fs::create_dir(&api).unwrap();
    fs::write(
        api.join("api_v3_repos_demo_sample_pulls.json"),
        r#"[{"number":1,"updated_at":"2026-11-20T08:00:00Z","title":"Synthetic change","state":"open"}]"#,
    )
    .unwrap();
    fs::write(
        api.join("api_v3_repos_demo_sample_pulls_7.json"),
        r#"{"number":7,"title":"Synthetic pull request","state":"closed","merged_at":"2026-11-20T08:00:00Z"}"#,
    ).unwrap();
    let mut home = common::prepare_step(
        &Setup {
            id: "project-with-custom-repository-api",
            cli: &[],
            files: &[
                ZONE, PLAIN,
                ("work/projects.yaml", "projects: {alpha: {sources: [{kind: repo, ref: demo/sample, checked_at: '2026-11-20T07:00:00+00:00'}]}}\n"),
                ("work/connectors.yaml", "connectors: [{kind: github, api: 'https://github.example.com/api/v3', token: 'env:CB_SYNTHETIC_TOKEN'}]\n"),
            ],
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    );
    common::with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        provider.path().to_str().unwrap(),
    );
    common::with_env(&mut home, "CB_SYNTHETIC_TOKEN", "synthetic");
    common::assert_same_tty(
        &home,
        &["work", "project", "check", "alpha", "--since"],
        "check a repository through a configured API",
    );
    common::assert_same_tty(
        &home,
        &["work", "project", "absorb", "alpha", "demo/sample"],
        "absorb a repository through a configured API",
    );
    common::assert_same_tty(
        &home,
        &[
            "work",
            "project",
            "absorb",
            "alpha",
            "https://github.example.com/demo/sample/pull/7",
        ],
        "absorb a pull request through the connector for the same host",
    );
}

#[test]
fn project_import_uses_the_https_proxy_for_sheets() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    strict(NOW);
    let mut home = common::prepare_step(
        &Setup {
            id: "sheet-https-proxy",
            cli: &[],
            files: &[ZONE, PLAIN],
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    );
    let project_lock = home.data.join("work/.projects.yaml.lock");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let end = std::time::Instant::now() + Duration::from_secs(20);
        let mut served = 0;
        let mut locked = 0;
        while served < 3 && std::time::Instant::now() < end {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    if fs::File::open(&project_lock).is_ok_and(|lock| lock.try_lock().is_err()) {
                        locked += 1;
                    }
                    // An accepted socket can inherit the listener's nonblocking mode.
                    stream.set_nonblocking(false).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .unwrap();
                    let mut head = BufReader::new(&stream);
                    let mut line = String::new();
                    head.read_line(&mut line).unwrap();
                    assert!(line.starts_with("CONNECT docs.google.com:443 "), "{line:?}");
                    loop {
                        line.clear();
                        if head.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                            break;
                        }
                    }
                    stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    served += 1;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("{error}"),
            }
        }
        (served, locked)
    });
    common::with_env(&mut home, "https_proxy", &proxy);
    common::with_env(&mut home, "NO_PROXY", "");
    let (seen, _) = common::compare_live(
        &home,
        &[
            "work",
            "project",
            "import",
            "https://docs.google.com/spreadsheets/d/synthetic/edit",
        ],
        true,
        "sheet import sends an HTTPS CONNECT to the proxy",
    );
    assert!(seen
        .stdout
        .contains("could not reach docs.google.com (URLError)"));
    assert_eq!(server.join().unwrap(), (3, 3));
}

#[test]
fn project_sync_removes_a_personal_note_from_an_external_memory_file() {
    strict(NOW);
    let home = common::prepare_step(
        &Setup {
            id: "project-sync-external-personal",
            cli: &[],
            files: &[
                ZONE,
                PLAIN,
                (
                    "work/projects.yaml",
                    "projects: {alpha: {sources: [], memory: '~/notes.md'}}\n",
                ),
                (
                    "work/feed/events.jsonl",
                    "{\"id\":\"sample-event\",\"personal\":true}\n",
                ),
            ],
        },
        tempfile::tempdir().unwrap(),
        |home, _| {
            let file = home.home.join("notes.md");
            let personal = "- Synthetic personal event";
            let contents = format!("# Alpha notes\n\n## 2026-11-20 work tools\n\n{personal}\n");
            fs::write(&file, &contents).unwrap();
            let state = serde_json::json!({"files":{
                file.canonicalize().unwrap().to_str().unwrap(): {
                    "hash": careerbrew_memory::digest(&contents),
                    "notes": {
                        careerbrew_memory::digest("sample-event"):
                            [careerbrew_memory::digest(personal), "2026-11-20"]
                    }
                }
            }});
            fs::write(home.data.join("work/memory-sync.json"), state.to_string()).unwrap();
        },
    );
    let capture = |side: &Side| {
        let mut result = observe(&home, &["work", "project", "sync"], side);
        result.files.retain(|file| {
            !file.starts_with("work/projects.yaml ") && !file.starts_with("work/memory-sync.json ")
        });
        let projects = fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
        let projects = careerbrew_setup::value::yaml_read(&projects).unwrap();
        let state = fs::read_to_string(home.data.join("work/memory-sync.json")).unwrap();
        let state: serde_json::Value = serde_json::from_str(&state).unwrap();
        let notes = fs::read_to_string(home.home.join("notes.md")).unwrap();
        (result, projects, state, notes)
    };
    let want = capture(&Side::Python);
    assert_eq!(want.0.code, Some(0));
    assert!(want
        .0
        .stdout
        .contains("1 note(s) of personal events removed"));
    assert!(!want.3.contains("Synthetic personal event"));
    assert_eq!(capture(&Side::Native), want);
    assert_eq!(capture(&Side::Console), want);
}

#[test]
fn project_absorb_writes_notes_to_the_projects_own_or_inherited_memory() {
    strict(NOW);
    let home = common::prepare_step(
        &Setup {
            id: "absorb-into-memory",
            cli: &[],
            files: &[
                ZONE,
                PLAIN,
                ("work/projects.yaml", "projects: {alpha: {sources: [], memory: notes.md}, beta: {sources: [], parent: alpha}}\n"),
                ("notes.md", "# Synthetic project notes\n"),
                ("decision.md", "Owner agreed to ship the synthetic sample.\n"),
            ],
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    );
    let source = home.data.join("decision.md");
    for name in ["alpha", "beta"] {
        let args = ["work", "project", "absorb", name, source.to_str().unwrap()];
        let capture = |side: &Side| {
            let mut seen = common::observe_tty(&home, &args, side);
            seen.files.retain(|file| {
                !file.starts_with("work/projects.yaml ")
                    && !file.starts_with("work/memory-sync.json ")
            });
            let projects = fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
            let projects = careerbrew_setup::value::yaml_read(&projects).unwrap();
            let state = fs::read_to_string(home.data.join("work/memory-sync.json")).unwrap();
            let state: serde_json::Value = serde_json::from_str(&state).unwrap();
            (seen, projects, state)
        };
        let want = capture(&Side::Python);
        assert_eq!(want.0.code, Some(0));
        assert!(want
            .0
            .stdout
            .contains("1 note(s) written to the project memory"));
        assert_eq!(capture(&Side::Native), want);
        assert_eq!(capture(&Side::Console), want);
    }
}

#[test]
fn project_import_resolves_a_csv_in_a_named_unix_home() {
    use std::io::Write;

    strict(NOW);
    let user = std::process::Command::new("/usr/bin/id")
        .arg("-un")
        .output()
        .unwrap();
    assert!(user.status.success());
    let user = std::str::from_utf8(&user.stdout).unwrap().trim();
    let named = format!("~{user}");
    let account_home =
        careerbrew_vault::keyfile::expand_user(&named, std::path::Path::new("")).unwrap();
    let mut sheet = tempfile::Builder::new()
        .prefix(".careerbrew-project-import-")
        .suffix(".csv")
        .tempfile_in(account_home)
        .unwrap();
    sheet
        .write_all(b"name,title\nalpha,Synthetic goal\n")
        .unwrap();
    let path = format!(
        "{named}/{}",
        sheet.path().file_name().unwrap().to_str().unwrap()
    );
    let home = common::prepare_setup(&Setup {
        id: "project-import-named-home",
        cli: &[&["work", "project", "add", "alpha"]],
        files: &[ZONE, PLAIN],
    });
    let (seen, _) = common::compare_live(
        &home,
        &["work", "project", "import", &path],
        true,
        "use the home of a named account",
    );
    assert_eq!(seen.code, Some(0));
}

#[test]
fn project_checks_and_absorbs_tracker_chat_and_document_connector_reads() {
    strict(NOW);
    let provider = tempfile::tempdir().unwrap();
    for (path, data) in [
        (
            "issues.example.com/rest_api_3_issue_DEMO-12.json",
            r#"{"fields":{"summary":"Synthetic tracker work","status":{"name":"Done"},"updated":"2026-11-20T08:00:00+0000"}}"#,
        ),
        (
            "issues.example.com/rest_api_3_search_jql.json",
            r#"{"issues":[{"key":"DEMO-13","fields":{"updated":"2026-11-19T08:00:00+0000","status":{"name":"Open"}}}]}"#,
        ),
        (
            "slack.com/api_search.messages.json",
            r#"{"ok":true,"messages":{"matches":[{"ts":"1795161600.125","permalink":"https://example.com/message"}]}}"#,
        ),
        (
            "www.googleapis.com/drive_v3_files_demo-doc.json",
            r#"{"name":"Synthetic document","modifiedTime":"2026-11-20T08:00:00Z"}"#,
        ),
        (
            "www.googleapis.com/drive_v3_files_demo-doc_comments.json",
            r#"{"comments":[{"content":"Synthetic comment","modifiedTime":"2026-11-20T08:20:00Z","resolved":false}]}"#,
        ),
    ] {
        let file = provider.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, data).unwrap();
    }
    let mut home = common::prepare_setup(&Setup {
        id: "project-with-live-connector-fixtures",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("work/projects.yaml", concat!(
                "projects:\n  alpha:\n    sources:\n",
                "    - {kind: tracker, ref: DEMO-12, checked_at: '2026-11-20T07:00:00+00:00'}\n",
                "    - {kind: chat, ref: CDEMO, checked_at: '2026-11-20T07:00:00+00:00'}\n",
                "    - {kind: doc, ref: demo-doc, checked_at: '2026-11-20T07:00:00+00:00'}\n",
            )),
            ("work/connectors.yaml", concat!(
                "connectors:\n",
                "- {kind: jira, base_url: 'https://issues.example.com', token: 'env:CB_SYNTHETIC_TOKEN'}\n",
                "- {kind: slack, token: 'env:CB_SYNTHETIC_TOKEN'}\n",
                "- {kind: gdocs, token: 'env:CB_SYNTHETIC_TOKEN'}\n",
            )),
        ],
    });
    common::with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        provider.path().to_str().unwrap(),
    );
    common::with_env(&mut home, "CB_SYNTHETIC_TOKEN", "synthetic");
    common::assert_same_tty(
        &home,
        &["work", "project", "check", "alpha", "--since"],
        "check tracker, chat, and document connectors",
    );
    for reference in [
        "DEMO-12",
        "#CDEMO",
        "https://docs.google.com/document/d/demo-doc/edit",
    ] {
        common::assert_same_tty(
            &home,
            &["work", "project", "absorb", "alpha", reference],
            "absorb a source using a configured connector",
        );
    }
}

#[test]
fn malformed_promise_receipts_report_stale_observations_like_python() {
    strict(NOW);
    // Use the same saved project format as the app's writer.
    const OBSERVATION: &str = "projects:
  sample:
    kind: promise
    promise:
      due: '2026-11-19'
      pm_observation:
        day: '2026-11-19'
        revision: 0123456789abcdef0123456789abcdef
        state: done
        due: ''
";
    let before = common::prepare_setup(&Setup {
        id: "promise-receipt-valid",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("work/projects.yaml", OBSERVATION),
            SAVED_PM,
            BINDING,
            RECEIPT,
        ],
    });
    let listed = observe(
        &before,
        &["work", "promise", "outcomes", "--json"],
        &Side::Python,
    );
    let proposals: serde_json::Value = serde_json::from_str(&listed.stdout).unwrap();
    let proposal = proposals["outcomes"][0]["id"].as_str().unwrap();
    let malformed = common::prepare_setup(&Setup {
        id: "promise-receipt-extra-field",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("work/projects.yaml", OBSERVATION),
            SAVED_PM,
            BINDING,
            (
                RECEIPT.0,
                r#"{"id":"slack:D291:123.456","extra":"obsolete"}"#,
            ),
        ],
    });
    for args in [
        &["work", "promise", "outcomes", "--json"][..],
        &["work", "promise", "stats", "--days", "30", "--json"][..],
    ] {
        let (result, _) =
            common::compare_live(&malformed, args, true, "report the invalid saved receipt");
        assert!(result
            .events
            .iter()
            .any(|event| event.contains("invalidreceipt") && event.contains("pm-receipt")));
    }
    common::assert_same_tty(
        &malformed,
        &["work", "promise", "accept", proposal, "--yes"],
        "refuse a stale observation with an invalid saved receipt",
    );
}

#[test]
fn linkedin_pack_keeps_public_proofs_and_writes_a_private_report() {
    strict(NOW);
    let home = common::prepare_setup(&Setup {
        id: "linkedin-private-proof-pack",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("profile.yaml", "public_repos: [sample/demo]\n"),
            ("work/evidence.jsonl", concat!(
                "{\"id\":\"n1\",\"kind\":\"note\",\"title\":\"Improved sample build performance by 40%\",\"tags\":[\"impact\"],\"at\":\"2026-11-19\",\"url\":\"https://github.com/sample/demo/pull/1\"}\n",
                "{\"id\":\"n2\",\"kind\":\"note\",\"title\":\"Closed PROJ-42 after a review with DemoSecret\",\"at\":\"2026-11-19\",\"url\":\"https://example.com/private\"}\n",
                "{\"id\":\"n3\",\"kind\":\"note\",\"title\":\"Reviewed a synthetic personal note\",\"personal\":true,\"at\":\"2026-11-19\"}\n",
            )),
            ("sensitive-terms.txt", "DemoSecret\n"),
        ],
    });
    let (seen, _) = common::compare_live(
        &home,
        &[
            "work",
            "linkedin",
            "--pack",
            "--role",
            "Software engineer",
            "--since",
            "2026-11-01",
        ],
        true,
        "private proof pack with approved and held material",
    );
    assert_eq!(seen.code, Some(0));
    assert!(seen.stdout.contains("proof pack: 2 accomplishment(s)"));
    let html = fs::read_to_string(home.data.join("out/reports/latest.html")).unwrap();
    assert!(html.contains("https://github.com/sample/demo/pull/1"));
    assert!(!html.contains("DemoSecret") && !html.contains("PROJ-42"));
}

#[test]
fn linkedin_uses_the_policy_approved_remote_route_and_matches_its_unavailability() {
    strict(NOW);
    let mut home = common::prepare_step(
        &Setup {
            id: "linkedin-approved-remote-model",
            cli: &[],
            files: &[
                ZONE, PLAIN,
                ("machine.yaml", "role: personal\n"),
                ("work/evidence.jsonl", "{\"id\":\"n1\",\"kind\":\"note\",\"title\":\"Improved synthetic search quality\",\"tags\":[\"quality\"],\"at\":\"2026-11-19\"}\n"),
            ],
        },
        tempfile::tempdir().unwrap(),
        |home, _| {
            let plugin = home.home.join("sample-model-policy");
            fs::create_dir(&plugin).unwrap();
            fs::write(plugin.join("careerbrew-plugin.yaml"), concat!(
                "name: sample-model-policy\nversion: '1'\npolicy:\n",
                "  allowed_routes: [sample-model]\n  allowed_hosts: [model.example.com]\n",
                "  agent_may_read_business: true\n",
            )).unwrap();
            let done = common::python(home, &["plugin", "add", plugin.to_str().unwrap()])
                .env("CAREERBREW_NATIVE", "off").output().unwrap();
            assert!(done.status.success(), "{done:?}");
        },
    );
    let checkout = home._dir.path().join("model-checkout");
    fs::create_dir_all(checkout.join("config")).unwrap();
    fs::create_dir_all(checkout.join("src")).unwrap();
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    common::copy_tree(
        &repo.join("src/careerbrew"),
        &checkout.join("src/careerbrew"),
    );
    fs::copy(repo.join("pyproject.toml"), checkout.join("pyproject.toml")).unwrap();
    for folder in ["crates", "knowledge"] {
        std::os::unix::fs::symlink(repo.join(folder), checkout.join(folder)).unwrap();
    }
    for file in ["Cargo.toml", "config/native-routes.txt"] {
        fs::copy(repo.join(file), checkout.join(file)).unwrap();
    }
    fs::write(
        checkout.join("config/models.yaml"),
        concat!(
            "routes:\n- name: sample-model\n  provider: ollama\n  private_data: true\n",
            "  model: synthetic:1b\n  base_url: https://model.example.com/v1\n",
        ),
    )
    .unwrap();
    common::with_env(
        &mut home,
        "CAREERBREW_NATIVE_REPO",
        checkout.to_str().unwrap(),
    );
    common::with_env(
        &mut home,
        "PYTHONPATH",
        checkout.join("src").to_str().unwrap(),
    );
    common::with_env(&mut home, "CAREERBREW_MODEL_SERVERS", "");
    common::with_env(&mut home, "CAREERBREW_LLM", "on");
    let (seen, _) = common::compare_live(
        &home,
        &["work", "linkedin", "--show"],
        true,
        "configured HTTPS model allowed by the plugin",
    );
    assert_eq!(seen.code, Some(0));
    assert!(seen
        .events
        .iter()
        .any(|event| event.contains("llm.unavailable") && event.contains("sample-model")));
}

#[test]
fn proof_import_rejects_a_cache_without_an_index_or_json_lines() {
    strict(NOW);
    let home = common::prepare_step(
        &Setup {
            id: "empty-proof-cache",
            cli: &[],
            files: &[PLAIN, ZONE],
        },
        tempfile::tempdir().unwrap(),
        |home, _| {
            fs::create_dir(home.home.join("empty-cache")).unwrap();
        },
    );
    let (result, _) = common::compare_live(
        &home,
        &["work", "proofs", "import", "~/empty-cache"],
        true,
        "empty cache",
    );
    assert_eq!(result.code, Some(2));
    assert!(result.stdout.contains("the folder has no index file"));
    assert!(!result
        .files
        .iter()
        .any(|file| file.starts_with("work/proofs/")));
}

#[cfg(target_os = "linux")]
fn spawn_native_tty(home: &common::Home, args: &[&str]) -> (std::process::Child, fs::File) {
    let (reader, tty) = common::terminal_pair();
    let mut cmd = std::process::Command::new(common::BIN);
    common::base(&mut cmd, home);
    let child = cmd
        .args(args)
        .stdin(tty.try_clone().unwrap())
        .stdout(tty.try_clone().unwrap())
        .stderr(tty)
        .spawn()
        .unwrap();
    (child, reader)
}

#[cfg(target_os = "linux")]
#[test]
fn promise_accept_keeps_an_unrelated_edit_made_while_waiting() {
    strict(NOW);
    let home = common::prepare_setup(&Setup {
        id: "promise-accept-unrelated-edit",
        cli: &[],
        files: &[
            PLAIN,
            ZONE,
            SAVED_PM,
            RECEIPT,
            BINDING,
            (
                "work/projects.yaml",
                "projects:
  sample:
    kind: promise
    promise:
      due: '2026-11-19'
      pm_observation:
        day: '2026-11-19'
        revision: 0123456789abcdef0123456789abcdef
        state: done
        due: ''
",
            ),
        ],
    });
    let listed = observe(
        &home,
        &["work", "promise", "outcomes", "--json"],
        &Side::Python,
    );
    let rows: serde_json::Value = serde_json::from_str(&listed.stdout).unwrap();
    let proposal = rows["outcomes"][0]["id"].as_str().unwrap();
    common::restore(&home);
    let path = home.data.join("day/.pm-sent-2026-11-19.lock");
    let lock = careerbrew_vault::lock::acquire_exact(&path).unwrap();
    let (mut child, _terminal) =
        spawn_native_tty(&home, &["work", "promise", "accept", proposal, "--yes"]);
    assert!(common::waiting_on_lock(&child, &path));
    let projects = home.data.join("work/projects.yaml");
    let before = fs::read_to_string(&projects).unwrap();
    fs::write(
        &projects,
        format!("{before}  other:\n    title: Concurrent edit\n"),
    )
    .unwrap();
    drop(lock);
    assert!(child.wait().unwrap().success());
    let saved = fs::read_to_string(projects).unwrap();
    assert!(saved.contains("Concurrent edit") && saved.contains("closed: done"));
}

#[cfg(target_os = "linux")]
#[test]
fn absorb_uses_the_memory_path_current_when_the_lock_is_acquired() {
    strict(NOW);
    let home = common::prepare_setup(&Setup {
        id: "absorb-memory-path-race",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "work/projects.yaml",
                "projects: {alpha: {sources: [], memory: old.md}}\n",
            ),
            (
                "decision.md",
                "Owner agreed to ship the synthetic sample.\n",
            ),
            ("old.md", "# Old notes\n"),
            ("new.md", "# New notes\n"),
        ],
    });
    let lock_path = home.data.join("work/.memory-sync.lock");
    let lock = careerbrew_vault::lock::acquire_exact(&lock_path).unwrap();
    let source = home.data.join("decision.md");
    let (mut child, _terminal) = spawn_native_tty(
        &home,
        &[
            "work",
            "project",
            "absorb",
            "alpha",
            source.to_str().unwrap(),
        ],
    );
    assert!(common::waiting_on_lock(&child, &lock_path));
    let projects = home.data.join("work/projects.yaml");
    let before = fs::read_to_string(&projects).unwrap();
    fs::write(&projects, before.replace("old.md", "new.md")).unwrap();
    drop(lock);
    assert!(child.wait().unwrap().success());
    assert_eq!(
        fs::read_to_string(home.data.join("old.md")).unwrap(),
        "# Old notes\n"
    );
    let notes = fs::read_to_string(home.data.join("new.md")).unwrap();
    assert_eq!(notes.matches("Owner agreed to ship").count(), 1);
    assert!(fs::read_to_string(projects)
        .unwrap()
        .contains("absorbed: 1 note(s)"));
}

#[test]
fn draft_replace_names_the_claimed_draft_in_the_owner_terminal() {
    strict(NOW);
    let home = common::prepare_setup(&Setup {
        id: "owner-claimed-draft",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            ("in/draft.txt", "Thanks for the synthetic update.\n"),
            (
                "work/sessions.json",
                r#"{"claims": [{"at": "2026-11-20T08:00:00+00:00", "resource": "slack-draft:C999/1", "session": "sess-7", "until": "2026-11-21T23:00:00+00:00"}], "sessions": [{"day": "2026-11-20", "ended": "", "id": "sess-7", "project": "synth", "started": "2026-11-20T08:00:00+00:00"}]}"#,
            ),
        ],
    });
    let path = home.data.join("in/draft.txt");
    let args = [
        "draft",
        "replace",
        "C999/1",
        "--file",
        path.to_str().unwrap(),
    ];
    let want = common::observe_tty(&home, &args, &Side::Python);
    assert_eq!(want.code, Some(1));
    assert!(want.stdout.contains("slack-draft:C999/1 is claimed"));
    common::assert_same_tty(&home, &args, "show the claimed draft to the owner");
}

#[cfg(target_os = "linux")]
#[test]
fn adding_a_source_keeps_an_edit_made_while_waiting_for_projects() {
    strict(NOW);
    let home = common::prepare_setup(&Setup {
        id: "source-project-lock-race",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "work/projects.yaml",
                "projects: {alpha: {sources: []}, other: {title: Before, sources: []}}\n",
            ),
        ],
    });
    let lock_path = home.data.join("work/.projects.yaml.lock");
    let lock = careerbrew_vault::lock::acquire_exact(&lock_path).unwrap();
    let (mut child, _terminal) = spawn_native_tty(
        &home,
        &["work", "project", "source", "alpha", "tracker", "DEMO-7"],
    );
    assert!(common::waiting_on_lock(&child, &lock_path));
    let projects = home.data.join("work/projects.yaml");
    let before = fs::read_to_string(&projects).unwrap();
    fs::write(&projects, before.replace("Before", "Concurrent edit")).unwrap();
    drop(lock);
    assert!(child.wait().unwrap().success());
    let text = fs::read_to_string(projects).unwrap();
    assert!(text.contains("Concurrent edit") && text.contains("DEMO-7"));
}

#[test]
fn project_commands_read_a_pinned_clock_without_seconds() {
    strict(NOW);
    let mut home = common::prepare_setup(&Setup {
        id: "clock-without-seconds",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "work/projects.yaml",
                "projects: {alpha: {sources: [{kind: tracker, ref: DEMO-7}]}}\n",
            ),
        ],
    });
    common::with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T09:00+00:00");
    // `sync` still gives this clock form to Python (#1935); both must agree.
    for (args, must_serve) in [
        (&["work", "project", "check", "nope", "--since"][..], true),
        (&["work", "project", "sync"], false),
    ] {
        common::compare_live(&home, args, must_serve, "a clock without seconds");
    }
}
