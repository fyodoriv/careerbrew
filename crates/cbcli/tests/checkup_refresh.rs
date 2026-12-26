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
    let home = Home::new(&[SETTINGS, (LEDGER, old)]);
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
    let home = Home::new(&[SETTINGS]);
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
    let home = Home::new(&[SETTINGS]);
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
    let home = Home::new(&[SETTINGS]);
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
    let home = Home::new(&[SETTINGS]);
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
    let home = Home::new(&[SETTINGS]);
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
    use std::io::Write;
    let (home, answers) = stale_repo("[]");
    home.ok(
        NOW,
        &["work", "project", "source", "billing", "repo", "acme/other"],
    );
    // The first answer is a pipe, so the other step runs during the first read.
    let folder = std::path::Path::new(&answers).join("api.github.com");
    let pipe = folder.join("repos_acme_billing_pulls.json");
    std::fs::remove_file(&pipe).unwrap();
    let made = std::process::Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .unwrap();
    assert!(made.success());
    std::fs::write(folder.join("repos_acme_other_pulls.json"), "[]").unwrap();
    let env = [
        ("CAREERBREW_HTTP_FIXTURES", answers.as_str()),
        ("SYNTH_TOKEN", "synthetic"),
    ];
    let (code, out, err) = std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut answer = std::fs::OpenOptions::new().write(true).open(&pipe).unwrap();
            home.ok(
                NOW,
                &[
                    "work",
                    "project",
                    "check",
                    "billing",
                    "acme/other",
                    "--status",
                    "checked by another step",
                ],
            );
            answer.write_all(b"[]").unwrap();
        });
        home.run_with(NOW, &env, &["checkup"])
    });
    assert!(out.contains("refreshed 1"), "exit {code}: {out}{err}");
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
        let home = Home::new(&[SETTINGS]);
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
    let home = Home::new(&[SETTINGS]);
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
    let home = Home::new(&[SETTINGS]);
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

/// A hand-over after the refresh would make Python send the requests again,
/// so every refusal comes before the first one.
#[test]
fn a_run_that_hands_over_has_sent_no_request() {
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
    let home = Home::new(&[SETTINGS]);
    plugin(&home, "policy:\n  agent_may_read_business: true\n");
    github(&home, &api);
    home.ok(NOW, &["work", "project", "add", "billing"]);
    let source = [
        "work",
        "project",
        "source",
        "billing",
        "repo",
        "acme/billing",
    ];
    home.ok(NOW, &source);
    // The run page names the data folder, and only an ASCII path is native.
    let odd = home.base.join("dat\u{e9}");
    std::fs::rename(&home.data, &odd).unwrap();
    let env = [
        ("SYNTH_TOKEN", "synthetic"),
        ("CAREERBREW_HOME", odd.to_str().unwrap()),
    ];
    let (code, out, err) = home.run_with(NOW, &env, &["checkup"]);
    assert_eq!(code, 64, "{out}{err}");
    assert_eq!(count.load(Ordering::SeqCst), 0, "{out}{err}");
    // The control: the same source is read once the folder is ASCII again.
    std::fs::rename(&odd, &home.data).unwrap();
    let (code, out, err) = home.run_with(NOW, &env[..1], &["checkup"]);
    assert!(count.load(Ordering::SeqCst) > 0, "exit {code}: {out}{err}");
}

/// A stale repository with a notes file, a github connector, and a recorded
/// pull-request answer.
fn stale_repo(pulls: &str) -> (Home, String) {
    let home = Home::new(&[SETTINGS]);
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
