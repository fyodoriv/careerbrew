//! The source refresh of `checkup` without Python (#2129): synthetic homes,
//! no network.
mod port_home;
use port_home::Home;

const NOW: &str = "2026-10-20T09:00:00";
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
const LEDGER: &str = "work/projects.yaml";
const OUTLOOK: &str = "https://outlook.office.com/mail/inbox/id/AAQkSYNTH";
const APP: &str = "https://app.example.net/board/1";

/// Install a synthetic plugin that lets an agent read business data.
fn plugin(home: &Home, extra: &str) {
    let dir = home.base.join("policy-plugin");
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = format!(
        "name: test-policy\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic policy.\n{extra}"
    );
    std::fs::write(dir.join("careerbrew-plugin.yaml"), manifest).unwrap();
    home.ok(NOW, &["plugin", "add", dir.to_str().unwrap()]);
}

fn checkup(home: &Home, args: &[&str]) -> String {
    let (code, out, err) = home.run(NOW, args);
    assert!(code == 0 || code == 1, "{args:?} exit {code}: {out}{err}");
    out
}

fn sources(home: &Home, project: &str) -> Vec<serde_json::Value> {
    let text = home.read(LEDGER);
    let canon = careerbrew_vault::json_yaml::yaml_read(&text).unwrap();
    let every = careerbrew_setup::value::from_canon(&canon);
    every["projects"][project]["sources"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn a_refresh_repairs_old_refs_and_keeps_the_reference_choice() {
    let old = "projects:
  billing:
    sources:
    - {kind: tracker, ref: 'https://jira.example.com/browse/PROJ-7', checked_at: null, status: '', reference: true}
    - {kind: tracker, ref: PROJ-7, checked_at: null, status: ''}
    - {kind: chat, ref: '#C0123', checked_at: null, status: ''}
    - {kind: chat, ref: C0123, checked_at: null, status: ''}
    - {kind: repo, ref: 'https://github.com/acme/billing/tree/main/src', checked_at: null, status: ''}
    - {kind: repo, ref: acme/billing, checked_at: null, status: ''}
";
    let home = Home::with_scan_repo(&[SETTINGS, (LEDGER, old)]);
    let out = checkup(&home, &["checkup"]);
    assert!(
        out.contains("refreshed 0, proposed 0 new source(s)"),
        "{out}"
    );
    let rows = sources(&home, "billing");
    let refs: Vec<(&str, &str)> = rows
        .iter()
        .map(|row| (row["kind"].as_str().unwrap(), row["ref"].as_str().unwrap()))
        .collect();
    assert_eq!(
        refs,
        [
            ("tracker", "PROJ-7"),
            ("chat", "C0123"),
            ("repo", "acme/billing")
        ]
    );
    assert_eq!(rows[0]["reference"].as_bool(), Some(true));
    let saved = home.read(LEDGER);
    checkup(&home, &["checkup"]);
    assert_eq!(home.read(LEDGER), saved);
}

#[test]
fn a_tracked_sign_in_link_stays_stale_and_is_never_fetched() {
    let home = Home::with_scan_repo(&[SETTINGS]);
    plugin(&home, "policy:\n  agent_may_read_business: true\n");
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(NOW, &["work", "project", "absorb", "billing", OUTLOOK]);
    let out = checkup(&home, &["checkup"]);
    assert!(out.contains("project sources fresh (0 stale)"), "{out}");
    home.ok(
        NOW,
        &["work", "project", "reference", "billing", OUTLOOK, "--off"],
    );
    let out = checkup(&home, &["checkup"]);
    assert!(out.contains("1 stale; stalest: billing url"), "{out}");
    let rows = sources(&home, "billing");
    let reason = rows[0]["stale_reason"].as_str().unwrap();
    assert!(reason.contains("sign-in"), "{reason}");
}

#[test]
fn a_url_outside_allowed_hosts_is_one_you_read_not_a_failure() {
    let home = Home::with_scan_repo(&[SETTINGS]);
    plugin(
        &home,
        "agent_reads: [slack, gdocs]\npolicy:\n  agent_may_read_business: true\n  allowed_hosts: [example.org]\n",
    );
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(NOW, &["work", "project", "source", "billing", "url", APP]);
    let saved = home.read(LEDGER);
    let out = checkup(&home, &["checkup"]);
    assert!(
        out.contains("pass  project sources fresh (0 stale)"),
        "{out}"
    );
    assert_eq!(home.read(LEDGER), saved, "nothing is read or marked");
    let show = home.ok(NOW, &["work", "project", "show", "billing"]);
    assert!(show.contains("allowed_hosts"), "{show}");
}

#[test]
fn a_url_the_agent_reads_passes_checkup_and_is_never_fetched() {
    let home = Home::with_scan_repo(&[SETTINGS]);
    plugin(
        &home,
        "agent_reads: [slack, gdocs, url]\npolicy:\n  agent_may_read_business: true\n  allowed_hosts: [example.org]\n",
    );
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(NOW, &["work", "project", "source", "billing", "url", APP]);
    let out = checkup(&home, &["checkup"]);
    assert!(out.contains("1 more the agent reads itself"), "{out}");
    assert!(
        out.contains("pass  project sources fresh (0 stale"),
        "{out}"
    );
    let rows = sources(&home, "billing");
    let reason = rows[0]["stale_reason"].as_str().unwrap();
    assert!(reason.contains("the agent reads url sources"), "{reason}");
    assert!(!home.data.join("work/.memory-sync.lock").exists());
    assert_ne!(rows[0]["reference"].as_bool(), Some(true));
}

/// One stale local doc, and a notes file with a link that is not read yet.
fn unread_notes(link: &str) -> Home {
    let home = Home::with_scan_repo(&[SETTINGS]);
    plugin(&home, "policy:\n  agent_may_read_business: true\n");
    let design = home.base.join("design.txt");
    std::fs::write(&design, "Decision: ship the synthetic plan\n").unwrap();
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(
        NOW,
        &[
            "work",
            "project",
            "source",
            "billing",
            "doc",
            design.to_str().unwrap(),
        ],
    );
    let ledger = home
        .read(LEDGER)
        .replace("memory: ''", "memory: work/notes.md");
    home.write(LEDGER, &ledger);
    // Not read yet: the first append imports it, which writes the records.
    home.write("work/notes.md", &format!("status: on track\n- {link}\n"));
    home
}

#[test]
fn a_refresh_does_not_trip_over_its_own_note_and_runs_once() {
    let home = unread_notes("https://github.com/acme/other/pull/3");
    let out = checkup(&home, &["checkup"]);
    // The row counts the link that the notes import added.
    assert!(
        out.contains("FAIL  project sources fresh (1 stale; stalest: billing url"),
        "{out}"
    );
    assert!(out.contains("refreshed 1, proposed 0"), "{out}");
    checkup(&home, &["checkup"]);
    let notes = home.read("work/notes.md");
    assert_eq!(
        notes.matches("ship the synthetic plan").count(),
        1,
        "{notes}"
    );
    let rows = sources(&home, "billing");
    assert!(rows[0]["checked_at"].is_string(), "{rows:?}");
    assert!(rows.len() > 1, "the notes file was imported: {rows:?}");
    // The import saves keys sorted; the refresh puts the file's order back.
    let saved = home.read(LEDGER);
    assert!(saved.contains("- kind: doc\n      ref: "), "{saved}");
    assert!(
        saved.find("incarnation_id:") < saved.find("created_at:")
            && saved.find("created_at:") < saved.find("memory:"),
        "{saved}"
    );
}

/// A github connector with a synthetic token at `api`.
fn github(home: &Home, api: &str) {
    home.write(
        "work/sources.yaml",
        &format!("sources:\n- {{kind: github, api: '{api}', token: 'env:SYNTH_TOKEN'}}\n"),
    );
}

#[test]
fn a_change_made_while_a_source_is_read_is_kept() {
    use std::io::Write;
    let home = Home::with_scan_repo(&[SETTINGS]);
    plugin(&home, "policy:\n  agent_may_read_business: true\n");
    github(&home, "https://api.github.com");
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(
        NOW,
        &[
            "work",
            "project",
            "source",
            "billing",
            "repo",
            "acme/billing",
        ],
    );
    // Removed during the read: its failed mark must not fail the save.
    home.ok(NOW, &["work", "project", "add", "gone"]);
    home.ok(
        NOW,
        &["work", "project", "source", "gone", "repo", "acme/gone"],
    );
    // The recorded answer is a pipe: the run waits in its read until the
    // other writer has changed the file.
    let answers = home.base.join("http");
    std::fs::create_dir_all(answers.join("api.github.com")).unwrap();
    let pipe = answers.join("api.github.com/repos_acme_billing_pulls.json");
    let made = std::process::Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .unwrap();
    assert!(made.success());
    let ledger = home.data.join(LEDGER);
    let writer = std::thread::spawn(move || {
        let mut answer = std::fs::OpenOptions::new().write(true).open(pipe).unwrap();
        let other = std::fs::read_to_string(&ledger).unwrap();
        // One project is removed and one is added.
        let kept = other[..other.find("  gone:").unwrap()].to_owned();
        std::fs::write(&ledger, kept + "  added:\n    sources: []\n    tasks: []\n").unwrap();
        answer
            .write_all(br#"[{"number": 7, "state": "open", "title": "Synthetic", "updated_at": "2030-01-01T00:00:00Z"}]"#)
            .unwrap();
    });
    let (code, out, err) = home.run_with(
        NOW,
        &[
            ("CAREERBREW_HTTP_FIXTURES", answers.to_str().unwrap()),
            ("SYNTH_TOKEN", "synthetic"),
        ],
        &["checkup"],
    );
    assert!(out.contains("refreshed 1"), "exit {code}: {out}{err}");
    writer.join().unwrap();
    let saved = home.read(LEDGER);
    assert!(saved.contains("\n  added:"), "{saved}");
    assert!(!saved.contains("\n  gone:"), "{saved}");
    let rows = sources(&home, "billing");
    assert_eq!(rows[0]["status"], "refreshed: 2 note(s)", "{rows:?}");
}

#[test]
fn a_source_another_step_checks_during_the_run_is_not_read_again() {
    use std::sync::Arc;
    const FIRST: &str = "http://pages.example.net/plan";
    const SECOND: &str = "http://pages.example.net/other";
    let home = Arc::new(with_source("url", FIRST));
    home.ok(
        NOW,
        &["work", "project", "source", "billing", "url", SECOND],
    );
    let listed = sources(&home, "billing");
    assert_eq!(listed.len(), 2);
    assert!(
        listed.iter().all(|row| row["checked_at"].is_null()),
        "{listed:?}"
    );

    // Stamp the other source after checkup has listed both, before the first reply.
    let checker = Arc::downgrade(&home);
    let (address, asked) = proxy(move |request| {
        if request == format!("GET {FIRST} HTTP/1.1") {
            checker.upgrade().unwrap().ok(
                NOW,
                &[
                    "work",
                    "project",
                    "check",
                    "billing",
                    SECOND,
                    "--status",
                    "checked by another step",
                ],
            );
        }
        PAGE
    });
    let (code, out, err) = home.run_with(NOW, &[("http_proxy", &address)], &["checkup"]);
    assert!(matches!(code, 0 | 1), "exit {code}: {out}{err}");
    assert!(out.contains("refreshed 1,"), "{out}{err}");
    let requests = asked.lock().unwrap();
    assert_eq!(*requests, [format!("GET {FIRST} HTTP/1.1")]);
    // Checkup prints only refreshed and proposed. Count skipped sources at the proxy.
    let skipped = listed
        .iter()
        .filter(|row| {
            let url = row["ref"].as_str().unwrap();
            !requests.contains(&format!("GET {url} HTTP/1.1"))
        })
        .count();
    assert_eq!(skipped, 1);
    let rows = sources(&home, "billing");
    assert_eq!(rows[1]["status"], "checked by another step", "{rows:?}");
}

#[test]
fn a_secret_backend_the_policy_forbids_sends_no_request() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let api = format!("https://{}", server.local_addr().unwrap());
    let count = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    std::thread::spawn(move || {
        for link in server.incoming() {
            seen.fetch_add(1, Ordering::SeqCst);
            drop(link);
        }
    });
    let env = [("SYNTH_TOKEN", "synthetic")];
    let absorb = ["work", "project", "absorb", "billing", "acme/billing"];
    let source = [
        "work",
        "project",
        "source",
        "billing",
        "repo",
        "acme/billing",
    ];
    for command in [&["checkup"][..], &absorb[..]] {
        let home = Home::with_scan_repo(&[SETTINGS]);
        plugin(
            &home,
            "policy:\n  agent_may_read_business: true\n  secret_backends: [keychain]\n",
        );
        github(&home, &api);
        home.ok(NOW, &["work", "project", "add", "billing"]);
        if command == ["checkup"] {
            home.ok(NOW, &source);
        }
        let (code, out, err) = home.run_with(NOW, &env, command);
        let rows = sources(&home, "billing");
        let reason = rows[0]["stale_reason"].as_str().unwrap_or_default();
        assert!(
            reason.contains("secret backend env is not allowed"),
            "{command:?} exit {code}: {out}{err}{rows:?}"
        );
    }
    assert_eq!(count.load(Ordering::SeqCst), 0);
    // The control: an allowed backend does reach the server.
    let home = Home::with_scan_repo(&[SETTINGS]);
    plugin(&home, "policy:\n  agent_may_read_business: true\n");
    github(&home, &api);
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(NOW, &source);
    let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
    assert!(count.load(Ordering::SeqCst) > 0, "exit {code}: {out}{err}");
    let rows = sources(&home, "billing");
    assert_eq!(rows[0]["stale_reason"], "repo could not be read (URLError)");
}

#[test]
fn a_link_outside_ascii_in_the_notes_still_gives_the_row() {
    let link = "https://example.com/caf\u{e9}";
    let home = unread_notes(link);
    let out = checkup(&home, &["checkup"]);
    let row = format!("FAIL  project sources fresh (1 stale; stalest: billing url {link}");
    assert!(out.contains(&row), "{out}");
    let notes = home.read("work/notes.md");
    assert_eq!(
        notes.matches("ship the synthetic plan").count(),
        1,
        "{notes}"
    );
    assert!(sources(&home, "billing")[0]["checked_at"].is_string());
}

#[test]
fn a_stale_local_file_with_a_space_stays_in_the_row() {
    let ledger = "projects:
  billing:
    sources:
    - {kind: doc, ref: '~/My Docs/plan.txt', checked_at: null, status: ''}
";
    let home = Home::with_scan_repo(&[SETTINGS]);
    plugin(
        &home,
        "agent_reads: [gdocs]\npolicy:\n  agent_may_read_business: false\n",
    );
    std::fs::create_dir(home.base.join("My Docs")).unwrap();
    std::fs::write(home.base.join("My Docs/plan.txt"), "Decision: synthetic\n").unwrap();
    home.write(LEDGER, ledger);
    // Reading is off, so the file stays stale after the refresh writes.
    let out = checkup(&home, &["checkup"]);
    // The save expands `~`.
    let row = format!(
        "1 stale; stalest: billing doc {}/My Docs/plan.txt",
        home.base.display()
    );
    assert!(out.contains(&row), "{out}");
    assert!(!out.contains("the agent reads itself"), "{out}");
}

type Asked = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

/// A loopback server that stands for an HTTP proxy, so a plain HTTP request
/// to any name reaches it. It keeps each request line and answers with the
/// body `answer` gives for it.
fn proxy(answer: impl Fn(&str) -> &'static str + Send + 'static) -> (String, Asked) {
    use std::io::{BufRead, BufReader, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    let asked = Asked::default();
    let seen = std::sync::Arc::clone(&asked);
    std::thread::spawn(move || {
        for link in server.incoming() {
            let mut link = link.unwrap();
            let mut lines = BufReader::new(link.try_clone().unwrap()).lines();
            let first = lines.next().unwrap().unwrap();
            while !lines.next().unwrap().unwrap().is_empty() {}
            let body = answer(&first);
            seen.lock().unwrap().push(first);
            // An answer that starts with a status line is sent as it is.
            let _ = if body.starts_with("HTTP/") {
                write!(link, "{body}")
            } else {
                write!(
                    link,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            };
        }
    });
    (address, asked)
}

/// A home with one project that holds one source.
fn with_source(kind: &str, reference: &str) -> Home {
    let home = Home::with_scan_repo(&[SETTINGS]);
    plugin(&home, "policy:\n  agent_may_read_business: true\n");
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(
        NOW,
        &["work", "project", "source", "billing", kind, reference],
    );
    home
}

/// A project whose saved ref is `saved`, as Python adds it.
fn with_saved(kind: &str, added: &str, saved: &str) -> Home {
    let home = with_source(kind, added);
    let ledger = home.read(LEDGER);
    assert!(ledger.contains(added), "{ledger}");
    home.write(LEDGER, &ledger.replace(added, saved));
    home
}

const PAGE: &str = "<html><head><title>Plan</title></head><body>\n<p>Decision: ship the synthetic plan</p>\n<p>Nothing here</p>\n<p>Caf\u{e9} launch</p>\n</body></html>\n<script launch: synthetic unclosed\n";

#[test]
fn a_plain_web_page_is_read_through_the_proxy() {
    let (address, asked) = proxy(|_| PAGE);
    let home = with_source("url", "http://pages.example.net/plan");
    let ledger = home
        .read(LEDGER)
        .replace("memory: ''", "memory: work/notes.md");
    home.write(LEDGER, &ledger);
    home.write("work/notes.md", "");
    let (code, out, err) = home.run_with(NOW, &[("http_proxy", &address)], &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    assert!(out.contains("refreshed 1, proposed 0"), "{out}{err}");
    assert_eq!(
        asked.lock().unwrap()[0],
        "GET http://pages.example.net/plan HTTP/1.1"
    );
    let notes = home.read("work/notes.md");
    assert!(
        notes.contains("Decision: ship the synthetic plan"),
        "{notes}"
    );
    assert!(notes.contains("Caf\u{e9} launch"), "{notes}");
    assert!(!notes.contains("Nothing here"), "{notes}");
    for tag in ["<p>", "</p>", "<body>"] {
        assert!(!notes.contains(tag), "{tag}: {notes}");
    }
    // A tag that is never closed is text, as in Python.
    assert!(
        notes.contains("<script launch: synthetic unclosed"),
        "{notes}"
    );
    assert_eq!(
        sources(&home, "billing")[0]["status"],
        "refreshed: 3 note(s)"
    );
}

#[test]
fn a_connector_over_plain_http_with_a_query_is_read() {
    let (address, asked) = proxy(|first| {
        if first.contains("/pulls?") {
            r#"[{"number": 7, "state": "open", "title": "Synthetic", "updated_at": "2030-01-01T00:00:00Z"}]"#
        } else {
            "[]"
        }
    });
    let home = with_source("repo", "acme/billing");
    github(&home, &format!("{address}/api?k=1"));
    let env = [("SYNTH_TOKEN", "synthetic")];
    let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    let line = "GET /api?k=1/repos/acme/billing/pulls?state=all&sort=updated&direction=desc&per_page=50 HTTP/1.1";
    assert!(
        asked.lock().unwrap().iter().any(|first| first == line),
        "{:?}",
        asked.lock().unwrap()
    );
    assert_eq!(
        sources(&home, "billing")[0]["status"],
        "refreshed: 2 note(s)"
    );
}

/// A project whose memory file is also its source, as `--memory` makes it.
fn memory_project(home: &Home, name: &str, memory: &str) {
    home.ok(NOW, &["work", "project", "add", name, "--memory", memory]);
}

fn synced_home() -> Home {
    let home = Home::with_scan_repo(&[SETTINGS]);
    plugin(&home, "policy:\n  agent_may_read_business: true\n");
    home
}

#[test]
fn a_restricted_pull_request_stamps_only_the_reference() {
    let home = Home::with_scan_repo(&[SETTINGS]);
    let memory = "work/billing-notes.md";
    memory_project(&home, "billing", memory);
    home.ok(
        NOW,
        &["work", "project", "source", "billing", "tracker", "PROJ-1"],
    );
    let url = "https://github.com/acme/billing/pull/41";
    let out = home.ok(NOW, &["work", "project", "absorb", "billing", url]);
    assert!(
        out.contains("reading business data is off here: stored the ref and date only"),
        "{out}"
    );
    let rows = sources(&home, "billing");
    let mut matching = rows.iter().filter(|row| row["ref"] == url);
    let saved = matching.next().unwrap();
    assert!(matching.next().is_none(), "{rows:?}");
    assert_eq!(saved["kind"], "url");
    assert_eq!(saved["checked_at"], "2026-10-20T09:00:00+00:00");
    assert!(!home.data.join(memory).try_exists().unwrap());
}

fn outside(dir: &tempfile::TempDir, name: &str, text: &str) -> String {
    let file = dir.path().canonicalize().unwrap().join(name);
    std::fs::write(&file, text).unwrap();
    file.to_str().unwrap().to_owned()
}

#[test]
fn a_synced_memory_source_is_read_into_the_project_and_stamped() {
    for text in [
        "status: on track\n- Decision: synthetic\n",
        "status: on track\r\n- Decision: synthetic\r\n",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let memory = outside(&dir, "billing.md", text);
        let home = synced_home();
        memory_project(&home, "billing", &memory);
        let out = checkup(&home, &["checkup"]);
        assert!(out.contains("refreshed 1, proposed 0"), "{out}");
        let rows = sources(&home, "billing");
        assert!(rows[0]["checked_at"].is_string(), "{rows:?}");
        assert_eq!(rows[0]["status"], "on track", "{rows:?}");
        assert_eq!(std::fs::read_to_string(&memory).unwrap(), text);
    }
}

/// `tests/unit/test_memory_sync.py`: the memory file is its own notes file, so
/// a refresh of the stale source must not copy a dated line into it again.
#[test]
fn a_stale_memory_source_is_not_copied_into_itself() {
    const LATER: &str = "2026-10-30T09:00:00";
    let text = "status: green\nShip the sample by 2026-11-01.\n";
    let dir = tempfile::tempdir().unwrap();
    let memory = outside(&dir, "billing.md", text);
    let home = synced_home();
    memory_project(&home, "billing", &memory);
    checkup(&home, &["checkup"]);
    let (code, out, err) = home.run(LATER, &["checkup"]);
    assert!(code == 0 || code == 1, "{out}{err}");
    assert!(out.contains("refreshed 1, proposed 0"), "{out}");
    assert_eq!(std::fs::read_to_string(&memory).unwrap(), text);
    let rows = sources(&home, "billing");
    assert_eq!(rows[0]["status"], "green", "{rows:?}");
    let stamp = rows[0]["checked_at"].as_str().unwrap_or_default();
    assert!(stamp.starts_with("2026-10-30"), "{rows:?}");
}

/// One sync reads both files, so the second source is skipped.
#[test]
fn two_synced_memory_sources_are_one_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let home = synced_home();
    for name in ["a", "b"] {
        let memory = outside(&dir, &format!("{name}.md"), "status: on track\n");
        memory_project(&home, name, &memory);
    }
    let out = checkup(&home, &["checkup"]);
    assert!(out.contains("refreshed 1, proposed 0"), "{out}");
    for name in ["a", "b"] {
        assert_eq!(sources(&home, name)[0]["status"], "on track");
    }
    let events = home.read("logs/events.jsonl");
    assert_eq!(
        events.matches("\"action\": \"check\"").count(),
        1,
        "{events}"
    );
}

/// The page's note reads the unread edit of the memory file, which stamps its
/// source, so the refresh does not count that source again.
#[test]
fn a_note_that_reads_the_memory_file_first_skips_its_source() {
    let dir = tempfile::tempdir().unwrap();
    let memory = outside(&dir, "billing.md", "status: on track\n");
    let home = synced_home();
    memory_project(&home, "billing", &memory);
    home.ok("2026-08-01T09:00:00", &["checkup"]);
    home.ok(
        NOW,
        &[
            "work",
            "project",
            "source",
            "billing",
            "url",
            "http://pages.example.net/plan",
        ],
    );
    std::fs::write(&memory, "status: at risk\n").unwrap();
    let checks = |home: &Home| {
        home.read("logs/events.jsonl")
            .matches("\"action\": \"check\"")
            .count()
    };
    let before = checks(&home);
    let (address, _) = proxy(|_| PAGE);
    let (code, out, err) = home.run_with(NOW, &[("http_proxy", &address)], &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    assert!(out.contains("refreshed 1, proposed 0"), "{out}{err}");
    assert_eq!(checks(&home) - before, 1);
    let rows = sources(&home, "billing");
    let row = rows.iter().find(|row| row["kind"] == "memory").unwrap();
    assert_eq!(row["status"], "at risk", "{rows:?}");
    assert!(
        row["checked_at"]
            .as_str()
            .unwrap()
            .starts_with("2026-10-20"),
        "{rows:?}"
    );
}

/// The sync adds `ABC-2` first, so a later read does not propose it.
#[test]
fn a_source_the_sync_added_is_not_proposed() {
    let dir = tempfile::tempdir().unwrap();
    let memory = outside(&dir, "billing.md", "- ABC-2 is next\n");
    // A loopback server, read directly by the refresh and the collect.
    let (address, _) = proxy(|first| {
        if first.contains("assignee") {
            r#"{"issues": []}"#
        } else if first.contains("/search/") {
            r#"{"issues": [{"key": "ABC-2", "fields": {"summary": "Synthetic"}}]}"#
        } else {
            r#"{"fields": {"summary": "Synthetic"}}"#
        }
    });
    let home = synced_home();
    memory_project(&home, "billing", &memory);
    home.ok(
        NOW,
        &["work", "project", "source", "billing", "tracker", "ABC-1"],
    );
    jira(&home, &address);
    let env = [("SYNTH_TOKEN", "synthetic")];
    let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    assert!(out.contains("refreshed 2, proposed 0"), "{out}{err}");
}

/// The page's note imports the edit that adds `ABC-2`, so the tracker read
/// after it does not propose it, though the memory source is skipped.
#[test]
fn a_source_a_note_write_imported_is_not_proposed() {
    let dir = tempfile::tempdir().unwrap();
    let memory = outside(&dir, "billing.md", "status: on track\n");
    let (address, _) = proxy(|first| {
        if first.contains("/plan") {
            PAGE
        } else if first.contains("assignee") {
            r#"{"issues": []}"#
        } else if first.contains("/search/") {
            r#"{"issues": [{"key": "ABC-2", "fields": {"summary": "Synthetic"}}]}"#
        } else {
            r#"{"fields": {"summary": "Synthetic"}}"#
        }
    });
    let home = synced_home();
    memory_project(&home, "billing", &memory);
    home.ok("2026-08-01T09:00:00", &["checkup"]);
    let page = format!("{address}/plan");
    for (kind, reference) in [("url", page.as_str()), ("tracker", "ABC-1")] {
        home.ok(
            NOW,
            &["work", "project", "source", "billing", kind, reference],
        );
    }
    jira(&home, &address);
    std::fs::write(&memory, "- ABC-2 is next\n").unwrap();
    let env = [("SYNTH_TOKEN", "synthetic")];
    let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    assert!(out.contains("refreshed 2, proposed 0"), "{out}{err}");
    let rows = sources(&home, "billing");
    assert!(rows.iter().any(|row| row["ref"] == "ABC-2"), "{rows:?}");
}

/// Alpha's page note comes before billing's tracker read, and billing's own
/// note, written after that read, imports `ABC-2`: the read did not know it.
/// With `later_sync`, a third project's memory file is synced after both.
fn a_ref_imported_after_its_read_is_counted(later_sync: bool) {
    let dir = tempfile::tempdir().unwrap();
    let alpha = outside(&dir, "alpha.md", "status: on track\n");
    let billing = outside(&dir, "billing.md", "status: on track\n");
    let (address, _) = proxy(|first| {
        if first.contains("/plan") {
            PAGE
        } else if first.contains("assignee") {
            r#"{"issues": []}"#
        } else if first.contains("/search/") {
            r#"{"issues": [{"key": "ABC-2", "fields": {"summary": "Synthetic"}}]}"#
        } else {
            r#"{"fields": {"summary": "Synthetic"}}"#
        }
    });
    let home = synced_home();
    memory_project(&home, "alpha", &alpha);
    memory_project(&home, "billing", &billing);
    if later_sync {
        let carol = outside(&dir, "carol.md", "status: on track\n");
        memory_project(&home, "carol", &carol);
    }
    home.ok("2026-08-01T09:00:00", &["checkup"]);
    let page = format!("{address}/plan");
    for (project, kind, reference) in [
        ("alpha", "url", page.as_str()),
        ("billing", "tracker", "ABC-1"),
    ] {
        home.ok(
            NOW,
            &["work", "project", "source", project, kind, reference],
        );
    }
    jira(&home, &address);
    std::fs::write(&alpha, "status: at risk\n").unwrap();
    std::fs::write(&billing, "- ABC-2 is next\n").unwrap();
    let env = [("SYNTH_TOKEN", "synthetic")];
    let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    let count = if later_sync { 3 } else { 2 };
    let line = format!("refreshed {count}, proposed 1");
    assert!(out.contains(&line), "{out}{err}");
}

#[test]
fn a_ref_the_reads_own_note_imports_is_counted() {
    a_ref_imported_after_its_read_is_counted(false);
}

#[test]
fn a_ref_a_later_sync_run_holds_is_counted() {
    a_ref_imported_after_its_read_is_counted(true);
}

/// The memory file and the tracker refresh, the
/// address with no answer stays stale, and child issues are only proposed.
#[test]
fn a_refresh_reads_each_stale_source_and_proposes_children() {
    let home = synced_home();
    let connectors = [
        "kind: jira, token: 'env:CB_T', base_url: 'https://jira.example.com', email: me@example.com",
        "kind: github, token: 'env:CB_T', user: me",
        "kind: gdocs, token: 'env:CB_T'",
        "kind: slack, token: 'env:CB_T'",
    ];
    let list: String = connectors
        .iter()
        .map(|row| format!("- {{{row}}}\n"))
        .collect();
    home.write("work/connectors.yaml", &format!("connectors:\n{list}"));
    memory_project(&home, "billing", "work/billing-notes.md");
    let url = "https://unknown-host.example.com/x";
    for (kind, reference) in [("tracker", "PROJ-7"), ("url", url)] {
        home.ok(
            NOW,
            &["work", "project", "source", "billing", kind, reference],
        );
    }
    // The collect takes a fixtures folder with no `..` in its name.
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/http")
        .canonicalize()
        .unwrap();
    let env = [
        ("CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap()),
        ("CB_T", "synthetic"),
    ];
    let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    assert!(
        out.contains(&format!("1 stale; stalest: billing url {url}")),
        "{out}{err}"
    );
    assert!(out.contains("refreshed 2, proposed"), "{out}{err}");
    let rows = sources(&home, "billing");
    let bad = rows
        .iter()
        .find(|row| row["kind"] == "url" && row["ref"] == url)
        .unwrap();
    assert!(
        bad["stale_reason"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty()),
        "{rows:?}"
    );
    assert!(rows.iter().all(|row| row["ref"] != "PROJ-101"), "{rows:?}");
    let canon = careerbrew_vault::json_yaml::yaml_read(&home.read(LEDGER)).unwrap();
    let saved = careerbrew_setup::value::from_canon(&canon);
    let proposed = saved["projects"]["billing"]["proposed"].as_array().unwrap();
    assert!(
        proposed.iter().any(|row| row["ref"] == "PROJ-101"),
        "{saved}"
    );
}

fn jira(home: &Home, address: &str) {
    home.write(
        "work/connectors.yaml",
        &format!(
            "connectors:\n- kind: jira\n  base_url: {address}\n  email: you@example.com\n  token: env:SYNTH_TOKEN\n"
        ),
    );
}

/// The evidence collect reads through the proxy, as Python's `urllib` does.
#[test]
fn a_collect_reads_through_the_proxy() {
    let (address, asked) = proxy(|_| "{}");
    let home = with_source("tracker", "ABC-1");
    jira(&home, "http://jira.example.invalid");
    let env = [
        ("http_proxy", address.as_str()),
        ("SYNTH_TOKEN", "synthetic"),
    ];
    let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    let asked = asked.lock().unwrap();
    assert!(
        asked
            .iter()
            .any(|first| first.starts_with("GET http://jira.example.invalid/rest/api/3/search")),
        "{asked:?}"
    );
}

/// The status or stale reason the one source keeps after a checkup.
fn said(home: &Home, env: &[(&str, &str)]) -> String {
    let (code, out, err) = home.run_with(NOW, env, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    let row = &sources(home, "billing")[0];
    row["stale_reason"]
        .as_str()
        .or_else(|| row["status"].as_str())
        .unwrap()
        .to_owned()
}

/// Each address is requested, or refused, as `urllib` does it.
#[test]
fn an_address_is_read_as_urllib_reads_it() {
    let failed = |class: &str| format!("url could not be read ({class})");
    for (reference, scheme, want, line) in [
        (
            "http://pages.example.net/plan#part",
            "http",
            "refreshed: 3 note(s)".to_owned(),
            Some("GET http://pages.example.net/plan#part HTTP/1.1"),
        ),
        (
            "http://pages.example.net/plan/\u{e9}",
            "http",
            failed("UnicodeEncodeError"),
            None,
        ),
        (
            "http://pages.example.net/plan",
            "socks5",
            failed("URLError"),
            None,
        ),
        (
            "http://pages.example.net/plan#caf\u{e9}",
            "http",
            failed("UnicodeEncodeError"),
            None,
        ),
    ] {
        let (address, asked) = proxy(|_| PAGE);
        let home = with_saved("url", "http://pages.example.net/added", reference);
        let address = address.replace("http://", &format!("{scheme}://"));
        assert_eq!(
            said(&home, &[("http_proxy", &address)]),
            want,
            "{reference} {scheme}"
        );
        let asked = asked.lock().unwrap();
        assert_eq!(
            asked.first().map(String::as_str),
            line,
            "{reference} {scheme}"
        );
    }
}

/// Check the entire home, including empty folders and lock files.
fn tree(root: &std::path::Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    for item in std::fs::read_dir(root).unwrap() {
        let path = item.unwrap().path();
        if path.is_dir() {
            files.extend(tree(&path));
            files.insert(path, vec![]);
        } else {
            files.insert(path.clone(), std::fs::read(path).unwrap());
        }
    }
    files
}

#[cfg(unix)]
#[test]
fn invalid_proxy_settings_stop_before_refresh_and_collect() {
    use std::os::unix::ffi::OsStrExt;
    let (address, asked) = proxy(|_| PAGE);
    let home = with_source("url", "http://pages.example.net/plan");
    let before = tree(&home.data);
    for (bad, why, fix) in [
        (
            "http://example.invalid:٨٠".as_bytes(),
            "the proxy port contains non-ASCII digits",
            "write the port with digits 0 to 9",
        ),
        (
            &b"http://example.invalid:\xff"[..],
            "the proxy setting is not UTF-8",
            "write the setting as UTF-8",
        ),
    ] {
        let out = std::process::Command::new(port_home::BIN)
            .arg("checkup")
            .env_clear()
            .env("HOME", &home.base)
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&home.data),
            )
            .env("CAREERBREW_NOW", NOW)
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
            .env("DO_NOT_TRACK", "1")
            .env("http_proxy", &address)
            .env("HTTPS_PROXY", std::ffi::OsStr::from_bytes(bad))
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty());
        assert_eq!(
            String::from_utf8(out.stderr).unwrap(),
            format!(
                "error: proxy settings, HTTPS_PROXY: {why} (fix: {fix}). Nothing was changed.\n"
            )
        );
        assert!(asked.lock().unwrap().is_empty());
        assert_eq!(tree(&home.data), before);
    }
    assert_eq!(
        said(
            &home,
            &[("http_proxy", &address), ("HTTPS_PROXY", &address)]
        ),
        "refreshed: 3 note(s)"
    );
    assert_eq!(asked.lock().unwrap().len(), 1);
}

/// An address `ureq` would change is sent as `urllib` sends it: straight to
/// its host, and to a proxy with its fragment.
#[test]
fn an_address_ureq_would_change_is_sent_as_it_is() {
    let path = "/a/../b/./{x}^`|\"<>%2e?q='y'";
    let (server, asked) = head_proxy(&[HELLO]);
    let home = with_saved(
        "url",
        "http://pages.example.net/added",
        &format!("http://{server}{path}#part"),
    );
    assert_eq!(said(&home, &[]), "refreshed: 1 note(s)");
    let want = format!("get {path} http/1.1\nhost: {server}\n").to_ascii_lowercase();
    assert!(
        asked.lock().unwrap()[0].starts_with(&want),
        "{:?}",
        asked.lock().unwrap()
    );

    let (server, asked) = head_proxy(&[HELLO]);
    let home = with_saved(
        "url",
        "http://pages.example.net/added",
        "http://pages.example.net/a/../{x}#part",
    );
    let setting = format!("http://{server}");
    assert_eq!(
        said(&home, &[("http_proxy", &setting)]),
        "refreshed: 1 note(s)"
    );
    assert!(
        asked.lock().unwrap()[0]
            .starts_with("get http://pages.example.net/a/../{x}#part http/1.1\n"),
        "{:?}",
        asked.lock().unwrap()
    );

    // `urllib` cuts the fragment at the last `#` and sends the others.
    let (server, asked) = head_proxy(&[HELLO]);
    let home = with_saved(
        "url",
        "http://pages.example.net/added",
        &format!("http://{server}/p#q#r"),
    );
    assert_eq!(said(&home, &[]), "refreshed: 1 note(s)");
    assert!(
        asked.lock().unwrap()[0].starts_with("get /p#q http/1.1\n"),
        "{:?}",
        asked.lock().unwrap()
    );
}

/// An `https://` one asks the proxy for a tunnel to its host.
#[test]
fn an_https_address_ureq_would_change_asks_for_a_tunnel() {
    let (server, asked) = head_proxy(&["HTTP/1.1 502 Bad Gateway\r\n\r\n"]);
    let home = with_saved(
        "url",
        "https://pages.example.net/added",
        "https://pages.example.net/{plan}",
    );
    let setting = format!("http://{server}");
    assert_eq!(
        said(&home, &[("https_proxy", &setting)]),
        "url could not be read (URLError)"
    );
    assert!(
        asked.lock().unwrap()[0].starts_with("connect pages.example.net:443 http/1.1\n"),
        "{:?}",
        asked.lock().unwrap()
    );
}

/// `urllib` tunnels to an `https://` proxy through `HTTPS_PROXY`.
#[test]
fn a_tls_proxy_behind_another_proxy_tunnels_before_the_get() {
    tls_proxy(true, true);
}

/// An unrelated HTTP proxy cannot prevent a device refresh over HTTPS.
/// The failed tunnel is one source error. The form stays inside TLS.
#[test]
fn outlook_uses_only_the_sign_in_proxy_once() {
    let (server, asked) = head_proxy(&["HTTP/1.1 502 Bad Gateway\r\n\r\n"]);
    let home=Home::with_scan_repo(&[SETTINGS,("work/connectors.yaml","connectors:\n- {kind: outlook, token: 'env:SAMPLE_TOKEN', auth: device, client_id: demo}\n")]);
    let setting = format!("http://{server}");
    let (code, out, err) = home.run_with(
        NOW,
        &[
            ("http_proxy", "https://proxy.example.net"),
            ("HTTPS_PROXY", &setting),
            ("SAMPLE_TOKEN", "sample"),
        ],
        &["checkup"],
    );
    assert!(matches!(code, 0 | 1), "{code} {out}{err}");
    assert!(out.contains("1 source error(s)"), "{out}{err}");
    let heads = asked.lock().unwrap();
    assert_eq!(heads.len(), 1);
    assert!(heads[0].starts_with("connect login.microsoftonline.com:443 "));
    assert!(!heads[0].contains("sample"));
}

/// The proxy's password is not carried to another host by a redirect.
#[test]
fn a_redirect_to_another_host_does_not_take_the_proxy_password() {
    let (server, asked) = head_proxy(&[
        "HTTP/1.1 302 Found\r\nLocation: http://other.example.net/next\r\nContent-Length: 0\r\n\r\n",
        HELLO,
    ]);
    let home = with_saved(
        "url",
        "http://pages.example.net/added",
        "http://someone@pages.example.net/plan",
    );
    let setting = format!("http://{}{server}", concat!("me", ":", "synthetic@"));
    assert_eq!(
        said(&home, &[("http_proxy", &setting)]),
        concat!(
            "redirect to another address refused for a request that carries a token ",
            "(other.example.net)"
        )
    );
    assert_eq!(asked.lock().unwrap().len(), 1);
}

/// A connector's changed address is sent as written too.
#[test]
fn a_connector_address_ureq_would_change_is_sent_as_it_is() {
    let (server, asked) = head_proxy(&[HELLO]);
    let home = with_source("url", "http://127.0.0.1:9/plan");
    jira(&home, &format!("http://{server}/{{site}}"));
    home.run_with(NOW, &[("SYNTH_TOKEN", "synthetic")], &["checkup"]);
    let asked = asked.lock().unwrap();
    assert!(
        asked[0].starts_with("get /{site}/rest/api/3/myself http/1.1\n"),
        "{asked:?}"
    );
}

#[test]
fn a_sign_in_redirect_keeps_the_source_stale() {
    let (server, _) = head_proxy(&[
        "HTTP/1.1 302 Found\r\nLocation: /login\r\nContent-Length: 0\r\n\r\n",
        "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n<html><title>Sign in</title><form><input type=\"password\"></form></html>",
    ]);
    let home = with_saved(
        "url",
        "http://pages.example.net/added",
        &format!("http://{server}/plan"),
    );
    let before = sources(&home, "billing")[0]["checked_at"].clone();
    assert_eq!(said(&home, &[]), "page requires sign-in");
    assert_eq!(sources(&home, "billing")[0]["checked_at"], before);
}

/// The next address of a redirect is sent as `urllib` writes it.
#[test]
fn a_redirect_target_is_not_encoded_again() {
    let (server, asked) = head_proxy(&[
        "HTTP/1.1 302 Found\r\nLocation: /{next} page \r\nContent-Length: 0\r\n\r\n",
        HELLO,
    ]);
    let home = with_saved(
        "url",
        "http://pages.example.net/added",
        &format!("http://{server}/{{plan}}"),
    );
    assert_eq!(said(&home, &[]), "refreshed: 1 note(s)");
    let asked = asked.lock().unwrap();
    assert!(
        asked[1].starts_with("get /{next}%20page%20 http/1.1\n"),
        "{asked:?}"
    );
}

/// A setting that names no server is a row of the run.
#[test]
fn a_proxy_setting_that_names_no_server_is_recorded() {
    let home = with_source("url", "http://pages.example.net/plan");
    assert_eq!(
        said(&home, &[("http_proxy", "http://[no:pe]:8080")]),
        "url could not be read (URLError)"
    );
}

/// A memory file inside the data folder that is not UTF-8 is Python's to
/// stop on, and the run hands over before any request.
#[test]
fn invalid_utf8_inside_the_data_folder_hands_over_before_any_request() {
    let (address, asked) = proxy(|_| PAGE);
    let home = with_source("url", "http://pages.example.net/plan");
    let memory = home.data.join("notes.md");
    std::fs::write(&memory, b"status: on track \xff\n").unwrap();
    memory_project(&home, "other", memory.to_str().unwrap());
    let (code, out, err) = home.run_with(NOW, &[("http_proxy", &address)], &["checkup"]);
    assert_eq!(code, 64, "{out}{err}");
    assert!(asked.lock().unwrap().is_empty(), "{out}{err}");
}

/// A bad proxy setting stops a collection before the refresh
/// sends anything.
#[test]
fn invalid_proxy_port_stops_a_connector_before_any_request() {
    let (_, asked) = proxy(|_| PAGE);
    let home = with_source("url", "http://pages.example.net/plan");
    jira(&home, "http://jira.example.invalid");
    let env = [
        ("http_proxy", "http://127.0.0.1:٨٠"),
        ("SYNTH_TOKEN", "synthetic"),
    ];
    let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
    assert_eq!(code, 1, "{out}{err}");
    assert_eq!(err,"error: proxy settings, http_proxy: the proxy port contains non-ASCII digits (fix: write the port with digits 0 to 9). Nothing was changed.\n");
    assert!(asked.lock().unwrap().is_empty(), "{out}{err}");
}

/// A sign-in page in place of JSON is the source's row, through a proxy too.
#[test]
fn a_page_that_is_no_json_is_a_row_of_the_collect() {
    let (address, asked) = proxy(|_| "<html>sign in</html>");
    let home = with_source("tracker", "ABC-1");
    jira(&home, "http://jira.example.invalid");
    let env = [
        ("http_proxy", address.as_str()),
        ("SYNTH_TOKEN", "synthetic"),
    ];
    let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    assert!(!asked.lock().unwrap().is_empty(), "{out}{err}");
    assert!(out.contains("1 source error(s)"), "{out}{err}");
    assert_eq!(
        sources(&home, "billing")[0]["stale_reason"],
        "tracker could not be read (JSONDecodeError)"
    );
}

/// A proxy that is down is a row of the run, as in Python, not a hand-over
/// after requests.
#[test]
fn a_dead_proxy_is_recorded_and_the_checkup_goes_on() {
    let dead = {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", server.local_addr().unwrap())
    };
    let home = with_source("tracker", "ABC-1");
    jira(&home, "http://jira.example.invalid");
    let env = [("http_proxy", dead.as_str()), ("SYNTH_TOKEN", "synthetic")];
    let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    assert_eq!(
        sources(&home, "billing")[0]["stale_reason"],
        "tracker could not be read (URLError)"
    );
}

/// `urllib` sends CONNECT to a proxy of any scheme for an https address.
#[test]
fn a_socks_address_gets_connect_for_an_https_page() {
    let (address, asked) = proxy(|_| "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
    let home = with_source("url", "https://pages.example.net/plan");
    let address = address.replace("http://", "socks5://");
    assert_eq!(
        said(&home, &[("https_proxy", &address)]),
        "url could not be read (URLError)"
    );
    assert_eq!(
        asked.lock().unwrap()[0],
        "CONNECT pages.example.net:443 HTTP/1.1"
    );
}

#[test]
fn a_local_file_source_is_read_in_any_shape_python_reads() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let mut big = "x\n".repeat(600_000);
    big.push_str("decided: caf\u{e9}\n");
    std::fs::write(base.join("caf\u{e9}.md"), big).unwrap();
    std::fs::write(
        base.join("bad.md"),
        b"decided: \xff\r\ntodo: one\x0crisk: two\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(base.join("bad.md"), base.join("link.md")).unwrap();
    std::fs::write(base.join("plain.md"), "").unwrap();
    let added = base.join("plain.md");
    for (name, want) in [
        ("caf\u{e9}.md", "refreshed: 1 note(s)"),
        ("link.md", "refreshed: 3 note(s)"),
    ] {
        let saved = base.join(name);
        let home = with_saved("doc", added.to_str().unwrap(), saved.to_str().unwrap());
        assert_eq!(said(&home, &[]), want, "{name}");
    }
}

/// Windows line endings in a memory file inside the data folder, and source
/// refs in an old form, sync without Python.
#[test]
fn a_sync_reads_windows_line_endings_and_repairs_old_refs() {
    let home = Home::with_scan_repo(&[SETTINGS]);
    plugin(&home, "policy:\n  agent_may_read_business: true\n");
    let memory = home.data.join("notes.md");
    let text = "tracker: ABC-12\r\nlinks: https://github.com/acme/billing\u{c}status: on track\r\n";
    std::fs::write(&memory, text).unwrap();
    memory_project(&home, "billing", memory.to_str().unwrap());
    let ledger = home.read(LEDGER).replace(
        "    tasks: []",
        "    - {kind: chat, ref: '#C0123', checked_at: null, status: ''}\n    - {kind: url, ref: ' https://example.net/x ', checked_at: null, status: ''}\n    tasks: []",
    );
    home.write(LEDGER, &ledger);
    home.ok(NOW, &["work", "project", "sync"]);
    let rows = sources(&home, "billing");
    let refs: Vec<&str> = rows
        .iter()
        .map(|row| row["ref"].as_str().unwrap())
        .collect();
    for want in ["C0123", "https://example.net/x", "ABC-12", "acme/billing"] {
        assert!(refs.contains(&want), "{want}: {refs:?}");
    }
    assert!(
        rows.iter().any(|row| row["status"] == "on track"),
        "{rows:?}"
    );
    assert_eq!(std::fs::read_to_string(&memory).unwrap(), text);
}

#[test]
fn a_memory_file_that_is_not_written_yet_stays_native() {
    let dir = tempfile::tempdir().unwrap();
    let memory = dir.path().canonicalize().unwrap().join("later.md");
    let home = synced_home();
    memory_project(&home, "billing", memory.to_str().unwrap());
    let out = checkup(&home, &["checkup"]);
    assert!(out.contains("refreshed 1, proposed 0"), "{out}");
    assert!(!memory.exists(), "{out}");
}

/// The synchronizer writes, so a clock it cannot read is refused before the
/// first request. #3059 intentional difference: a day on which the clocks
/// change is answered.
#[test]
fn a_synced_source_checks_the_clock_before_any_request() {
    let dir = tempfile::tempdir().unwrap();
    let memory = outside(&dir, "billing.md", "status: on track\n");
    // Without the synced source nothing writes, and the page is asked for.
    for (now, synced, refused) in [
        ("2026-11-01T09:00:00", true, false),
        ("2026-11-01T09:00:00", false, false),
        // The last day of the calendar has no next day.
        ("9999-12-31T09:00:00", true, true),
        ("9999-12-31T09:00:00", false, false),
    ] {
        let (address, asked) = proxy(|_| "nothing");
        let home = synced_home();
        home.write(
            "settings.yaml",
            "timezone: America/New_York\nrun_pages: false\n",
        );
        home.ok(NOW, &["work", "project", "add", "billing"]);
        let mut sources = vec![("url", "http://pages.example.net/plan")];
        if synced {
            sources.push(("memory", memory.as_str()));
        }
        for (kind, reference) in sources {
            home.ok(
                NOW,
                &["work", "project", "source", "billing", kind, reference],
            );
        }
        let env = [("http_proxy", address.as_str())];
        let (code, out, err) = home.run_with(now, &env, &["checkup"]);
        assert_eq!(
            code == 64,
            refused,
            "{now} {synced} exit {code}: {out}{err}"
        );
        assert_eq!(
            asked.lock().unwrap().is_empty(),
            refused,
            "{now} {synced}: {out}{err}"
        );
    }
}

#[test]
fn a_redirect_to_another_host_does_not_take_the_token() {
    let (address, asked) = proxy(|_| {
        "HTTP/1.1 302 Found\r\nLocation: http://localhost:9/x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    });
    let home = with_source("repo", "acme/billing");
    github(&home, &address);
    let env = [("SYNTH_TOKEN", "synthetic")];
    let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    assert_eq!(asked.lock().unwrap().len(), 1, "{out}{err}");
    let reason = sources(&home, "billing")[0]["stale_reason"].to_string();
    assert!(reason.contains("carries a token"), "{reason}");
}

#[test]
fn a_host_in_no_proxy_is_read_directly() {
    let (address, asked) = proxy(|_| "Decision: read directly\n");
    let page = format!("{address}/plan");
    let home = with_source("url", &page);
    // Nothing listens on this proxy: only a direct read can succeed.
    let env = [
        ("http_proxy", "http://127.0.0.1:9"),
        ("no_proxy", "127.0.0.1"),
    ];
    let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    assert_eq!(asked.lock().unwrap()[0], "GET /plan HTTP/1.1");
}

/// A Unicode folder name is valid. The refresh must run exactly once.
/// Invalid file contents still stop before any request, as checked by
/// `invalid_utf8_inside_the_data_folder_hands_over_before_any_request`.
#[test]
fn a_unicode_data_folder_refreshes_once_without_python() {
    use std::os::unix::fs::PermissionsExt;
    let (address, asked) = proxy(|_| PAGE);
    let mut home = with_source("url", "http://pages.example.net/plan");
    let odd = home.base.join("daté");
    std::fs::rename(&home.data, &odd).unwrap();
    home.data = odd;

    let python = home.base.join("python");
    std::fs::write(
        &python,
        "#!/bin/sh\n: > \"$HOME/python-started\"\nexit 99\n",
    )
    .unwrap();
    std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o755)).unwrap();
    for tool in ["python3", "uv"] {
        std::os::unix::fs::symlink(&python, home.base.join(tool)).unwrap();
    }
    let path = format!("{}:/usr/bin:/bin", home.base.display());
    let env = [
        ("http_proxy", address.as_str()),
        ("CAREERBREW_NATIVE_PYTHON", python.to_str().unwrap()),
        ("PATH", path.as_str()),
    ];
    let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
    assert!(
        matches!(code, 0 | 1) && out.contains("checkup:"),
        "exit {code}: {out}{err}"
    );
    assert!(!home.base.join("python-started").exists(), "{out}{err}");
    assert_eq!(
        *asked.lock().unwrap(),
        ["GET http://pages.example.net/plan HTTP/1.1"],
        "{out}{err}"
    );
}

/// A stale repository with a notes file, a github connector, and a recorded
/// pull-request answer.
fn stale_repo(pulls: &str) -> (Home, String) {
    let home = Home::with_scan_repo(&[SETTINGS]);
    plugin(&home, "policy:\n  agent_may_read_business: true\n");
    github(&home, "https://api.github.com");
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(
        NOW,
        &[
            "work",
            "project",
            "source",
            "billing",
            "repo",
            "acme/billing",
        ],
    );
    let ledger = home
        .read(LEDGER)
        .replace("memory: ''", "memory: work/notes.md");
    home.write(LEDGER, &ledger);
    let answers = home.base.join("http");
    std::fs::create_dir_all(answers.join("api.github.com")).unwrap();
    std::fs::write(
        answers.join("api.github.com/repos_acme_billing_pulls.json"),
        pulls,
    )
    .unwrap();
    let answers = answers.to_str().unwrap().to_owned();
    (home, answers)
}

#[test]
fn a_refresh_on_the_real_clock_stays_native() {
    let (home, answers) = stale_repo(
        r#"[{"number": 7, "state": "open", "title": "Synthetic", "updated_at": "2030-01-01T00:00:00Z"}]"#,
    );
    let env = [
        ("CAREERBREW_HTTP_FIXTURES", answers.as_str()),
        ("SYNTH_TOKEN", "synthetic"),
    ];
    let (code, out, err) = home.run_with("", &env, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    assert!(out.contains("refreshed 1"), "{out}");
    assert!(home.read("work/notes.md").contains("PR #7 open: Synthetic"));
}

#[test]
fn an_answer_of_another_shape_is_recorded_not_handed_over() {
    let (home, answers) =
        stale_repo(r#"[{"title": "Synthetic", "updated_at": "2030-01-01T00:00:00Z"}]"#);
    let env = [
        ("CAREERBREW_HTTP_FIXTURES", answers.as_str()),
        ("SYNTH_TOKEN", "synthetic"),
    ];
    let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    let rows = sources(&home, "billing");
    assert_eq!(rows[0]["stale_reason"], "repo could not be read (KeyError)");
}

/// What the answers are saved into is checked before the first request.
#[test]
fn a_notes_path_or_proposal_list_that_cannot_be_saved_sends_no_request() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let api = format!("https://{}", server.local_addr().unwrap());
    let count = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    std::thread::spawn(move || {
        for link in server.incoming() {
            seen.fetch_add(1, Ordering::SeqCst);
            drop(link);
        }
    });
    for (old, new) in [
        (
            "memory: work/notes.md",
            "memory: /nonexistent-synth/notes.md",
        ),
        ("proposed: []", "proposed: {synthetic: 1}"),
    ] {
        let (home, _) = stale_repo("[]");
        github(&home, &api);
        let saved = home.read(LEDGER);
        assert!(saved.contains(old), "{saved}");
        let ledger = saved.replace(old, new);
        home.write(LEDGER, &ledger);
        let env = [("SYNTH_TOKEN", "synthetic")];
        let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
        assert_eq!(code, 64, "{new}: {out}{err}");
        assert_eq!(count.load(Ordering::SeqCst), 0, "{new}");
    }
}

/// A home with one stale link and a plugin that allows one host.
fn one_host(allowed: &str, link: &str) -> Home {
    let ledger = format!(
        "projects:\n  billing:\n    sources:\n    - {{kind: url, ref: '{link}', checked_at: null, status: ''}}\n"
    );
    let home = Home::with_scan_repo(&[SETTINGS, (LEDGER, &ledger)]);
    plugin(
        &home,
        &format!("policy:\n  agent_may_read_business: true\n  allowed_hosts: ['{allowed}']\n"),
    );
    home
}

/// The two GitHub hosts are compared in small letters, so the saved reason is
/// the unset token and not the host.
#[test]
fn github_hosts_are_compared_in_small_letters() {
    let link = "https://github.acme.example/team/repo/pull/7";
    let home = one_host("github.acme.example", link);
    home.write(
        "work/connectors.yaml",
        "connectors:\n- kind: github\n  api: https://github.ACME.example/api/v3\n  token: env:SYNTH_TOKEN\n",
    );
    checkup(&home, &["checkup"]);
    let reason = sources(&home, "billing")[0]["stale_reason"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        reason,
        "secret env reference did not resolve (fix: `careerbrew connect <name>` or check the reference)"
    );
}

/// A watcher turn that may not read business data saves why the link of an
/// odd host is unread.
#[test]
fn a_watcher_turn_saves_why_an_odd_host_link_is_unread() {
    let ledger = "projects:\n  billing:\n    sources:\n    - {kind: url, ref: 'https://a~b.example.org/x', checked_at: null, status: ''}\n";
    let home = Home::with_scan_repo(&[SETTINGS, (LEDGER, ledger)]);
    plugin(&home, "policy:\n  allowed_hosts: ['a~b.example.org']\n");
    let (code, out, err) = home.run(NOW, &["day", "watch", "once"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(
        sources(&home, "billing")[0]["stale_reason"],
        "reading business data is off here (run checkup in your terminal)",
        "{out}{err}"
    );
}

/// Only the allowed URL belongs in the day log's stale source list.
#[test]
fn watcher_housekeeping_distinguishes_look_alike_hosts() {
    let ledger = "projects:\n  billing:\n    sources:\n    - {kind: url, ref: 'https://a~b.example.org/x'}\n    - {kind: url, ref: 'https://a_b.example.org/x'}\n";
    let home = Home::with_scan_repo(&[SETTINGS, (LEDGER, ledger)]);
    plugin(&home, "policy:\n  allowed_hosts: ['a~b.example.org']\n");
    home.ok(NOW, &["day", "watch", "once"]);
    let log = home.read("day/log-2026-10-20.md");
    assert!(log.contains("https://a~b.example.org/x"), "{log}");
    assert!(!log.contains("https://a_b.example.org/x"), "{log}");
}

/// `_` in an `allowed_hosts` entry is that character only.
#[test]
fn a_look_alike_host_is_not_the_allowed_one() {
    let home = one_host("a_b.example.org", "https://a~b.example.org/x");
    let saved = home.read(LEDGER);
    let out = checkup(&home, &["checkup"]);
    assert!(
        out.contains("pass  project sources fresh (0 stale)"),
        "{out}"
    );
    assert_eq!(home.read(LEDGER), saved, "nothing is read or marked");
}

/// An entry with other characters allows that host, as in Python: the link
/// is stale.
#[test]
fn an_allowed_entry_with_other_characters_allows_its_host() {
    let home = one_host("a~b.example.org", "https://a~b.example.org/x");
    let out = checkup(&home, &["checkup", "--offline"]);
    assert!(out.contains("(1 stale;"), "{out}");
}

/// The reading refresh of such a host sends the page request.
#[test]
fn a_marked_host_over_a_plain_proxy_is_read_as_python_does() {
    let (address, asked) = proxy(|_| PAGE);
    let home = one_host("a~b.example.org", "http://a~b.example.org/x");
    let (code, out, err) = home.run_with(NOW, &[("http_proxy", &address)], &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    assert!(out.contains("refreshed 1, proposed 0"), "{out}{err}");
    assert_eq!(
        asked.lock().unwrap()[0],
        "GET http://a~b.example.org/x HTTP/1.1"
    );
}

/// An entry outside ASCII allows its host, written in capitals, and the
/// reading refresh tunnels to the IDNA name.
#[test]
fn a_reading_refresh_of_an_allowed_host_outside_ascii_is_sent() {
    let (address, asked) = proxy(|_| "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
    let home = one_host(
        "b\u{fc}cher.example",
        "https://docs.B\u{dc}cher.example/plan",
    );
    let (code, out, err) = home.run_with(NOW, &[("https_proxy", &address)], &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    assert_eq!(
        asked.lock().unwrap().as_slice(),
        ["CONNECT docs.xn--bcher-kva.example:443 HTTP/1.1"],
        "{out}{err}"
    );
}

/// The whole host is made small, after `%` too, and an entry is not.
#[test]
fn a_percent_host_is_matched_in_small_letters() {
    for (allowed, stale) in [
        ("a%2fb.example.org", "(1 stale;"),
        ("a%2Fb.example.org", "(0 stale)"),
    ] {
        let home = one_host(allowed, "https://a%2Fb.example.org/x");
        let out = checkup(&home, &["checkup", "--offline"]);
        assert!(out.contains(stale), "{allowed}: {out}");
    }
}

/// A loopback proxy that keeps each whole request head.
fn head_proxy(answers: &'static [&'static str]) -> (String, Asked) {
    use std::io::{BufRead, BufReader, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap().to_string();
    let asked = Asked::default();
    let seen = std::sync::Arc::clone(&asked);
    std::thread::spawn(move || {
        for (link, answer) in server.incoming().zip(answers) {
            let mut link = link.unwrap();
            let head: Vec<String> = BufReader::new(link.try_clone().unwrap())
                .lines()
                .map(Result::unwrap)
                .take_while(|line| !line.is_empty())
                .collect();
            seen.lock()
                .unwrap()
                .push(head.join("\n").to_ascii_lowercase());
            let _ = write!(link, "{answer}");
        }
    });
    (address, asked)
}

const HELLO: &str =
    "HTTP/1.1 200 OK\r\nContent-Length: 17\r\nConnection: close\r\n\r\ndecided: chunked\n";

/// The proxy's own login goes with the request, as `urllib` sends it.
#[test]
fn a_proxy_with_a_password_gets_it_with_the_request() {
    let (server, asked) = head_proxy(&[HELLO]);
    let home = with_source("url", "http://pages.example.net/plan");
    let setting = format!("http://{}{server}", concat!("me", ":", "synthetic@"));
    assert_eq!(
        said(&home, &[("http_proxy", &setting)]),
        "refreshed: 1 note(s)"
    );
    let head = asked.lock().unwrap()[0].clone();
    // "me:synthetic" in base64.
    assert!(
        head.contains("\nproxy-authorization: basic bwu6c3ludghldglj"),
        "{head}"
    );
}

/// `urllib` sends an address with a user name to the proxy as it is, and
/// follows a redirect of it.
#[test]
fn an_address_with_a_user_name_is_sent_to_the_proxy_as_it_is() {
    let (server, asked) = head_proxy(&[
        "HTTP/1.1 302 Found\r\nLocation: /next\r\nContent-Length: 0\r\n\r\n",
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n11\r\ndecided: chunked\n\r\n0\r\n\r\n",
    ]);
    let home = with_saved(
        "url",
        "http://pages.example.net/added",
        "http://someone@pages.example.net/plan?q=1#part",
    );
    let setting = format!("http://{server}");
    assert_eq!(
        said(&home, &[("http_proxy", &setting)]),
        "refreshed: 1 note(s)"
    );
    let asked = asked.lock().unwrap();
    assert!(
        asked[0].starts_with(
            "get http://someone@pages.example.net/plan?q=1#part http/1.1\nhost: someone@pages.example.net\n"
        ),
        "{asked:?}"
    );
    assert!(
        asked[1].starts_with("get http://someone@pages.example.net/next http/1.1\n"),
        "{asked:?}"
    );
}

#[test]
fn an_https_address_with_a_user_name_only_asks_for_a_tunnel() {
    let (server, asked) = head_proxy(&["HTTP/1.1 200 OK\r\n\r\n"]);
    let home = with_saved(
        "url",
        "https://pages.example.net/added",
        "https://someone@pages.example.net/plan",
    );
    let setting = format!("http://{server}");
    assert_eq!(
        said(&home, &[("https_proxy", &setting)]),
        "url could not be read (URLError)"
    );
    assert!(
        asked.lock().unwrap()[0].starts_with("connect someone@pages.example.net:443 http/1.1\n"),
        "{:?}",
        asked.lock().unwrap()
    );
}

/// An `https://` proxy of a plain request is spoken to over TLS, and its
/// certificate is checked against the system's roots.
#[test]
fn a_tls_proxy_reads_a_plain_address() {
    tls_proxy(true, false);
}

/// A certificate the system does not trust gets no request.
#[test]
fn a_tls_proxy_with_an_untrusted_certificate_gets_no_request() {
    tls_proxy(false, false);
}

fn tls_proxy(trusted: bool, nested: bool) {
    use std::io::{BufRead, BufReader, Write};
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();
    let (cert, key) = (path("cert.pem"), path("key.pem"));
    // Without a file of its own, OpenSSL 1.1.1 adds a second basicConstraints.
    let config = path("openssl.cnf");
    std::fs::write(&config, "[req]\ndistinguished_name = dn\n[dn]\n").unwrap();
    let made = std::process::Command::new("openssl")
        .args([
            "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
        ])
        .args([
            "-subj",
            "/CN=localhost",
            "-addext",
            "subjectAltName=IP:127.0.0.1",
        ])
        .args(["-addext", "basicConstraints=critical,CA:FALSE"])
        .args(["-config", &config])
        .args(["-keyout", &key, "-out", &cert])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let der = path("key.der");
    let made = std::process::Command::new("openssl")
        .args([
            "pkcs8", "-topk8", "-nocrypt", "-in", &key, "-outform", "DER", "-out", &der,
        ])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let made = std::process::Command::new("openssl")
        .args([
            "x509",
            "-in",
            &cert,
            "-outform",
            "DER",
            "-out",
            &path("cert.der"),
        ])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let config = rustls::ServerConfig::builder_with_provider(std::sync::Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![std::fs::read(path("cert.der")).unwrap().into()],
        rustls::pki_types::PrivateKeyDer::Pkcs8(std::fs::read(&der).unwrap().into()),
    )
    .unwrap();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let asked = Asked::default();
    let seen = std::sync::Arc::clone(&asked);
    std::thread::spawn(move || {
        let (mut link, _) = server.accept().unwrap();
        if nested {
            let head: Vec<_> = BufReader::new(&link)
                .lines()
                .map(Result::unwrap)
                .take_while(|line| !line.is_empty())
                .collect();
            assert_eq!(head[0], "CONNECT 127.0.0.1:4443 HTTP/1.1");
            link.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .unwrap();
        }
        let session = rustls::ServerConnection::new(std::sync::Arc::new(config)).unwrap();
        let mut link = BufReader::new(rustls::StreamOwned::new(session, link));
        let mut first = String::new();
        if link.read_line(&mut first).is_err() {
            return; // the client refused the certificate
        }
        let mut line = first.clone();
        while line != "\r\n" {
            line.clear();
            link.read_line(&mut line).unwrap();
        }
        seen.lock().unwrap().push(first.trim_end().to_owned());
        let link = link.get_mut();
        let _ = write!(link, "{HELLO}");
        link.conn.send_close_notify();
        let _ = link.flush();
    });
    let home = with_source("url", "http://pages.example.net/plan");
    let setting = format!("https://127.0.0.1:{}", if nested { 4443 } else { port });
    let outer = format!("http://127.0.0.1:{port}");
    let mut env = vec![("http_proxy", setting.as_str())];
    if nested {
        env.push(("HTTPS_PROXY", outer.as_str()));
    }
    if trusted {
        env.push(("SSL_CERT_FILE", cert.as_str()));
    }
    let got = said(&home, &env);
    let asked = asked.lock().unwrap();
    if trusted {
        assert_eq!(got, "refreshed: 1 note(s)");
        assert_eq!(asked[0], "GET http://pages.example.net/plan HTTP/1.1");
    } else {
        assert_eq!(got, "url could not be read (URLError)");
        assert!(asked.is_empty(), "{asked:?}");
    }
}

/// #3297: the refresh exports the command's own clock. The collect after it
/// must not take that for a time that the caller gave.
#[test]
fn a_collect_after_a_refresh_reads_the_real_clock() {
    let (address, _asked) = proxy(|_| PAGE);
    let home = with_source("url", "http://pages.example.net/plan");
    let ledger = home
        .read(LEDGER)
        .replace("memory: ''", "memory: work/notes.md");
    home.write(LEDGER, &ledger);
    home.write("work/notes.md", "");
    home.write("work/sources.yaml", "sources:\n- kind: gh\n");
    let bin = home.base.join("fake-bin");
    std::fs::create_dir_all(&bin).unwrap();
    for (file, title) in [("new.json", "Released"), ("old.json", "Draft")] {
        let row = format!(
            r#"[{{"number":7,"title":"{title}","url":"https://example.test/o/r/pull/7","createdAt":"2026-10-10T00:00:00Z","closedAt":"","state":"open","repository":{{"nameWithOwner":"o/r"}},"isDraft":false}}]"#
        );
        std::fs::write(bin.join(file), row).unwrap();
    }
    // The first read waits for the next second, lets a second collect save
    // the old title, then answers with the new one.
    let gh = "#!/bin/sh\n[ \"$1\" = search ] || exit 1\ndir=$(dirname \"$0\")\nif [ -f \"$dir/overlap\" ]; then\n  rm \"$dir/overlap\"\n  start=$(date +%s)\n  turns=0\n  while [ \"$(date +%s)\" = \"$start\" ]; do\n    turns=$((turns+1))\n    [ $turns -lt 20000 ] || exit 1\n  done\n  env -u CAREERBREW_NOW \"$dir/second\" >/dev/null || exit 1\n  cat \"$dir/new.json\"\nelse\n  cat \"$dir/old.json\"\nfi\n";
    let second = format!("#!/bin/sh\nexec '{}' work collect\n", port_home::BIN);
    for (name, body) in [("gh", gh), ("second", second.as_str())] {
        let text = home.base.join("script.txt");
        std::fs::write(&text, body).unwrap();
        // Another process writes the script, so Linux never finds it busy.
        let done = std::process::Command::new("/usr/bin/install")
            .args(["-m", "755"])
            .args([&text, &bin.join(name)])
            .status()
            .unwrap();
        assert!(done.success());
    }
    std::fs::write(bin.join("overlap"), "").unwrap();
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let env = [("http_proxy", address.as_str()), ("PATH", path.as_str())];
    let (code, out, err) = home.run_with("", &env, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    assert!(out.contains("refreshed 1, proposed 0"), "{out}{err}");
    assert!(!bin.join("overlap").exists(), "{out}{err}");
    let rows = home.read("work/evidence.jsonl");
    assert!(rows.contains("Released"), "{rows}{out}{err}");
    assert!(!rows.contains("Draft"), "{rows}");
}
