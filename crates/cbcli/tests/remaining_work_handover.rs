//! New work inputs. Python answers are recorded (#2247).
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;

use common::{observe, strict, Home, Setup, Side};
use oracle::compare_live;
use serde_json::{json, Value};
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

/// A recorded home whose random root folder has one name in saved files.
fn prepare(setup: &Setup) -> Home {
    let mut home = oracle::prepare_setup(setup);
    let root = home._dir.path().to_str().unwrap().to_owned();
    home.aliases.push((root, "<root>"));
    let path = home.data.join("work/projects.yaml");
    // Only a setup command makes a random id. A planted file stays as it is.
    if let Some(text) = fs::read_to_string(&path)
        .ok()
        .filter(|_| !setup.cli.is_empty())
    {
        let fixed = fixed_ids(&text);
        if fixed != text {
            fs::write(&path, fixed).unwrap();
            keep(&home);
        }
    }
    home
}

/// `work project add` gives each home a new random id. Name it, so that a
/// recording and its replay start from the same files. The id holds letters,
/// so that YAML never reads it as a number.
fn fixed_ids(text: &str) -> String {
    let mut out = String::new();
    let mut run = String::new();
    for c in text.chars().chain(['\0']) {
        if c.is_ascii_hexdigit() {
            run.push(c);
            continue;
        }
        if run.len() == 32 {
            out.push_str("aaaaaaaaaaaa4aaa8aaaaaaaaaaaaaaa");
        } else {
            out.push_str(&run);
        }
        run.clear();
        if c != '\0' {
            out.push(c);
        }
    }
    out
}

/// Saves the live home as the one each run starts from.
fn keep(home: &Home) {
    let live = home.home.parent().unwrap();
    let saved = live.with_file_name("snap");
    fs::remove_dir_all(&saved).unwrap();
    common::copy_tree(live, &saved);
}

/// The memory state holds digests of a note file that names the random
/// folder. Name each digest after what it is of.
fn named_digests(state: &Value, notes: &str) -> Value {
    fn sort(value: &mut Value) {
        match value {
            Value::Array(items) => {
                items.iter_mut().for_each(sort);
                items.sort_by_key(Value::to_string);
            }
            Value::Object(map) => map.values_mut().for_each(sort),
            _ => {}
        }
    }
    let mut text = state.to_string();
    text = text.replace(&careerbrew_memory::digest(notes), "<file>");
    for (number, line) in notes.lines().enumerate() {
        text = text.replace(
            &careerbrew_memory::digest(line),
            &format!("<line {number}>"),
        );
    }
    let mut state = serde_json::from_str(&text).unwrap();
    sort(&mut state);
    state
}

/// A recorded home with more files or records than `setup` can name.
fn seeded(setup: &Setup, seed: impl FnOnce(&Home)) -> Home {
    let home = prepare(setup);
    common::restore(&home);
    seed(&home);
    let _ = fs::remove_file(home.data.join("logs/events.jsonl"));
    keep(&home);
    home
}

/// The input hash covers the data folder only: sign a file or folder that a
/// case makes beside it, as it was saved.
fn sign(home: &mut Home, path: &str) {
    let saved = home._dir.path().join("snap").join(path);
    home.oracle_inputs.push(saved);
}

/// Records what `run` returns for Python, which the console script must match,
/// and compares what it returns for the native binary.
fn same_as_python(home: &Home, args: &[&str], run: impl Fn(&Side) -> Value) {
    let key = oracle::next_case();
    let want = oracle::answer(&key, oracle::start(home, args), || {
        let want = run(&Side::Python);
        assert_eq!(run(&Side::Console), want, "console");
        want
    });
    assert_eq!(run(&Side::Native), want);
}

/// Sign the provider answers of a case, and name their random folder.
fn provided(home: &mut Home, provider: &std::path::Path) {
    let folder = provider.to_str().unwrap().to_owned();
    home.aliases.push((folder, "<provider>"));
    home.oracle_inputs.push(provider.to_owned());
}

/// A value with the case's random root folder named the same in each run.
fn portable(home: &Home, value: Value) -> Value {
    let root = home._dir.path().to_str().unwrap();
    let text = serde_json::to_string(&value).unwrap();
    // The user folder is named `home`, which the recorder reads as a machine path.
    let text = text.replace(home.home.to_str().unwrap(), "<user>");
    serde_json::from_str(&text.replace(root, "<root>")).unwrap()
}

/// The first proposal id in the outcome list. The listing must match Python.
/// The recorded output is filtered, so the id comes from the native run.
fn listed_proposal(home: &Home) -> String {
    let args = ["work", "promise", "outcomes", "--json"];
    compare_live(home, &args, true, "promise outcomes");
    let listed = observe(home, &args, &Side::Native);
    let outcomes: serde_json::Value = serde_json::from_str(&listed.stdout).unwrap();
    outcomes["outcomes"][0]["id"].as_str().unwrap().to_owned()
}

#[test]
fn draft_fit_reads_a_home_relative_thread_with_a_fractional_timestamp() {
    strict(NOW);
    let mut home = seeded(
        &Setup {
            id: "draft-home-thread",
            cli: &[],
            files: &[(".plaintext", "")],
        },
        |home| {
            std::fs::write(
                home.home.join("thread.json"),
                r#"[{"ts":1234.25,"text":"Thanks for the synthetic review."}]"#,
            )
            .unwrap();
        },
    );
    sign(&mut home, "home/thread.json");
    let (seen, _) = compare_live(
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
    let mut home = seeded(
        &Setup {
            id: "draft-plugin-business-grant",
            cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
            files: &[(".plaintext", "")],
        },
        |home| {
            std::fs::write(home.home.join("reply.txt"), "Synthetic draft reply.\n").unwrap();
            let done = oracle::setup_command(
                home,
                &["draft", "replace", "chat:sample", "--file", "~/reply.txt"],
            )
            .output()
            .unwrap();
            assert!(done.status.success(), "{done:?}");
            // Intentional difference (#58): only the native save writes a
            // receipt that a reply is awaited. The recording has none.
            std::fs::remove_dir_all(home.data.join("drafts/waiting")).unwrap();
        },
    );
    sign(&mut home, "home/reply.txt");
    let (seen, _) = compare_live(
        &home,
        &["draft", "show", "chat:sample"],
        true,
        "plugin grants saved draft access",
    );
    assert!(seen.stdout.contains("Synthetic draft reply."));
}
/// Intentional difference (#673): the native seed keys its proof ids, with a new
/// random key each time. Give the store the plain names of the recorded one.
fn plain_proof_store(home: &Home) {
    let key = home.data.join("work/proofs/id.key");
    if !key.exists() {
        return;
    }
    let records = home.data.join("work/proofs/records.jsonl");
    let rows = fs::read_to_string(&records).unwrap();
    let names = common::plain_proof_names(&rows, &[]);
    fs::write(&records, common::with_plain_names(&rows, &names)).unwrap();
    fs::remove_file(key).unwrap();
}

#[test]
fn proof_yaml_and_home_cache_merge_with_the_existing_store() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = seeded(
        &Setup {
            id: "proof-yaml-cache",
            cli: &[],
            files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
        },
        |home| {
            let cache = home.home.join("cache");
            fs::create_dir(&cache).unwrap();
            fs::write(home.home.join("seed.json"), format!("[{CLAIM}]")).unwrap();
            let seed =
                oracle::setup_command(home, &["work", "proofs", "save", "--file", "~/seed.json"])
                    .output()
                    .unwrap();
            assert!(seed.status.success(), "{seed:?}");
            plain_proof_store(home);
            fs::write(
                home.home.join("proofs.yaml"),
                "claims:\n- claim: Built a test suite!\n  project: Sample\n  date: '2026-11-19'\n  status: merged\n  role: led\n  verdict: pass\n  round: 2\n",
            )
            .unwrap();
            fs::write(cache.join("index.yaml"), format!("items: [{LINK}]\n")).unwrap();
            fs::write(cache.join("next.jsonl"), format!("{CLAIM}\n")).unwrap();
        },
    );
    sign(&mut home, "home/proofs.yaml");
    sign(&mut home, "home/cache");
    oracle::assert_same(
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
    oracle::assert_same(
        &home,
        &["work", "proofs", "import", "~/cache", "--json"],
        true,
        "import from a home-relative indexed cache",
    );
}
#[test]
fn project_import_updates_a_record_from_a_unicode_filename() {
    strict(NOW);
    let mut home = seeded(
        &Setup {
            id: "unicode-project-import-path",
            cli: &[&["work", "project", "add", "alpha"]],
            files: &[ZONE, PLAIN],
        },
        |home| {
            std::fs::write(
                home.home.join("Projet résumé.csv"),
                "name,title,trackers\nalpha,Synthetic project,DEMO-1\n",
            )
            .unwrap();
        },
    );
    sign(&mut home, "home/Projet résumé.csv");
    oracle::assert_same(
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
    let without_locks = prepare(&Setup {
        id: "confirmed-outcome-without-lock-files",
        cli: &[],
        files: &[(".plaintext", ""), FILE, SAVED_PM, RECEIPT, BINDING],
    });
    let proposal = &listed_proposal(&without_locks);
    let args = ["work", "promise", "accept", proposal, "--yes"];
    let want = terminal::observe_tty(&without_locks, &args, &Side::Python);
    assert_eq!(want.code, Some(0), "{want:?}");
    assert_eq!(
        terminal::observe_tty(&without_locks, &args, &Side::Native),
        want
    );
    assert_eq!(
        terminal::observe_tty(&without_locks, &args, &Side::Console),
        want
    );
}

#[test]
fn proof_save_accepts_a_yaml_list_on_standard_input() {
    strict(NOW);
    let mut home = prepare(&Setup {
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
    home.oracle_inputs.push(outside.clone());
    let args = ["work", "proofs", "save", "--file", "-", "--json"];
    let read = |side: &Side| {
        common::restore(&home);
        common::observe_configured(&home, &args, side, |cmd| {
            cmd.stdin(fs::File::open(&outside).unwrap());
        })
    };
    same_as_python(&home, &args, |side| {
        let seen = read(side);
        assert_eq!(seen.code, Some(0), "{seen:?}");
        oracle::result(&seen)
    });
}

#[test]
fn proof_import_accepts_an_index_with_a_separate_text_snapshot() {
    strict(NOW);
    let mut home = seeded(
        &Setup {
            id: "proof-index-attachment",
            cli: &[],
            files: &[PLAIN, ZONE],
        },
        |home| {
            let cache = home.home.join("cache");
            fs::create_dir(&cache).unwrap();
            fs::write(cache.join("source.txt"), "Matched synthetic source.\n").unwrap();
            fs::write(cache.join("index.yaml"),
                "proofs:\n- claim: Saved one synthetic proof\n  url: https://example.com/demo\n  files: [{file: source.txt, fetched_at: '2026-11-20T08:45:01+00:00'}]\n").unwrap();
        },
    );
    sign(&mut home, "home/cache");
    let (seen, _) = compare_live(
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
    let mut home = seeded(
        &Setup {
            id: "project-with-custom-repository-api",
            cli: &[],
            files: &[
                ZONE, PLAIN,
                ("work/projects.yaml", "projects: {alpha: {sources: [{kind: repo, ref: demo/sample, checked_at: '2026-11-20T07:00:00+00:00'}]}}\n"),
                ("work/connectors.yaml", "connectors: [{kind: github, api: 'https://github.example.com/api/v3', token: 'env:CB_SYNTHETIC_TOKEN'}]\n"),
            ],
        },
        |_| {},
    );
    provided(&mut home, provider.path());
    common::with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        provider.path().to_str().unwrap(),
    );
    common::with_env(&mut home, "CB_SYNTHETIC_TOKEN", "synthetic");
    terminal::assert_same_tty(
        &home,
        &["work", "project", "check", "alpha", "--since"],
        "check a repository through a configured API",
    );
    terminal::assert_same_tty(
        &home,
        &["work", "project", "absorb", "alpha", "demo/sample"],
        "absorb a repository through a configured API",
    );
    terminal::assert_same_tty(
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
    let mut home = prepare(&Setup {
        id: "sheet-https-proxy",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    let project_lock = home.data.join("work/.projects.yaml.lock");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    // Recording runs Python, the console script and the binary.
    let runs = if oracle::recording() { 3 } else { 1 };
    let server = std::thread::spawn(move || {
        let end = std::time::Instant::now() + Duration::from_secs(20);
        let mut served = 0;
        let mut locked = 0;
        while served < runs && std::time::Instant::now() < end {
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
    home.unrecorded.push("https_proxy");
    let (seen, _) = compare_live(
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
    assert_eq!(server.join().unwrap(), (runs, runs));
}

#[test]
fn project_sync_removes_a_personal_note_from_an_external_memory_file() {
    strict(NOW);
    let mut home = seeded(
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
        |home| {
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
    sign(&mut home, "home/notes.md");
    let args = ["work", "project", "sync"];
    let capture = |side: &Side| {
        let mut result = observe(&home, &args, side);
        result.files.retain(|file| {
            !file.starts_with("work/projects.yaml ") && !file.starts_with("work/memory-sync.json ")
        });
        let projects = fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
        let projects = careerbrew_setup::value::yaml_read(&projects).unwrap();
        let state = fs::read_to_string(home.data.join("work/memory-sync.json")).unwrap();
        let mut state: serde_json::Value = serde_json::from_str(&state).unwrap();
        if matches!(side, Side::Native) {
            // Intentional difference (#3216): the native record keeps the event
            // and date with no line, so that Undo can restore the note.
            let files = state["files"].as_object_mut().unwrap();
            let notes = files.values_mut().next().unwrap()["notes"]
                .as_object_mut()
                .unwrap();
            let kept = notes.remove(&careerbrew_memory::digest("sample-event"));
            assert_eq!(kept, Some(serde_json::json!([null, "2026-11-20"])));
        }
        let notes = fs::read_to_string(home.home.join("notes.md")).unwrap();
        assert_eq!(result.code, Some(0));
        assert!(result
            .stdout
            .contains("1 note(s) of personal events removed"));
        assert!(!notes.contains("Synthetic personal event"));
        portable(
            &home,
            json!([
                oracle::result(&result),
                format!("{projects:?}"),
                state,
                notes,
            ]),
        )
    };
    same_as_python(&home, &args, capture);
}

#[test]
fn project_absorb_writes_notes_to_the_projects_own_or_inherited_memory() {
    strict(NOW);
    let home = seeded(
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
        |_| {},
    );
    let source = home.data.join("decision.md");
    for name in ["alpha", "beta"] {
        let args = ["work", "project", "absorb", name, source.to_str().unwrap()];
        let capture = |side: &Side| {
            // Recorded as filtered: the whole screen record would hold digests
            // of files that name the random folder.
            // The replay has no Python, so the native side takes its own terminal.
            let mut seen = match side {
                Side::Native => common::native_terminal(&home, &args),
                _ => common::observe_tty(&home, &args, side),
            };
            seen.files.retain(|file| {
                !file.starts_with("work/projects.yaml ")
                    && !file.starts_with("work/memory-sync.json ")
            });
            let projects = fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
            let projects = careerbrew_setup::value::yaml_read(&projects).unwrap();
            let state = fs::read_to_string(home.data.join("work/memory-sync.json")).unwrap();
            let state: serde_json::Value = serde_json::from_str(&state).unwrap();
            assert_eq!(seen.code, Some(0));
            assert!(seen
                .stdout
                .contains("1 note(s) written to the project memory"));
            let notes = fs::read_to_string(home.data.join("notes.md")).unwrap();
            let state = named_digests(&state, &notes);
            portable(
                &home,
                json!([oracle::result(&seen), format!("{projects:?}"), state, notes]),
            )
        };
        same_as_python(&home, &args, capture);
    }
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
    let mut home = prepare(&Setup {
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
    provided(&mut home, provider.path());
    common::with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        provider.path().to_str().unwrap(),
    );
    common::with_env(&mut home, "CB_SYNTHETIC_TOKEN", "synthetic");
    terminal::assert_same_tty(
        &home,
        &["work", "project", "check", "alpha", "--since"],
        "check tracker, chat, and document connectors",
    );
    for reference in [
        "DEMO-12",
        "#CDEMO",
        "https://docs.google.com/document/d/demo-doc/edit",
    ] {
        terminal::assert_same_tty(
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
    let before = prepare(&Setup {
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
    let proposal = &listed_proposal(&before);
    let malformed = prepare(&Setup {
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
        let (result, _) = compare_live(&malformed, args, true, "report the invalid saved receipt");
        assert!(result
            .events
            .iter()
            .any(|event| event.contains("invalidreceipt") && event.contains("pm-receipt")));
    }
    terminal::assert_same_tty(
        &malformed,
        &["work", "promise", "accept", proposal, "--yes"],
        "refuse a stale observation with an invalid saved receipt",
    );
}

#[test]
fn linkedin_pack_keeps_public_proofs_and_writes_a_private_report() {
    strict(NOW);
    let home = prepare(&Setup {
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
    let (seen, _) = compare_live(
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
fn proof_import_rejects_a_cache_without_an_index_or_json_lines() {
    strict(NOW);
    let mut home = seeded(
        &Setup {
            id: "empty-proof-cache",
            cli: &[],
            files: &[PLAIN, ZONE],
        },
        |home| {
            fs::create_dir(home.home.join("empty-cache")).unwrap();
        },
    );
    sign(&mut home, "home/empty-cache");
    let (result, _) = compare_live(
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

#[test]
fn draft_replace_names_the_claimed_draft_in_the_owner_terminal() {
    strict(NOW);
    let home = prepare(&Setup {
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
    let want = terminal::observe_tty(&home, &args, &Side::Python);
    assert_eq!(want.code, Some(1));
    assert!(want.stdout.contains("slack-draft:C999/1 is claimed"));
    terminal::assert_same_tty(&home, &args, "show the claimed draft to the owner");
}

#[test]
fn project_commands_read_a_pinned_clock_without_seconds() {
    strict(NOW);
    let mut home = prepare(&Setup {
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
        compare_live(&home, args, must_serve, "a clock without seconds");
    }
}
