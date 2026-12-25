//! rust-28e (#452): the write path of "work.project.absorb" (a task link,
//! a new or saved tracker or channel source stamped "ref only", the match
//! and tie lines) and the `--since` line of "work.linkedin", in synthetic
//! homes, compared with the Python CLI byte for byte. Since rust-28n also
//! links (url, GitHub repo and item, doc and chat ids), local files and
//! `owner/repo` refs, and sign-in links kept as references.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::assert_same;
#[path = "common/seed.rs"]
pub mod seed;
fn prepare_setup(setup: &Setup) -> Home {
    let mut h = seed::prepare_setup(setup);
    h.aliases.push((repo().display().to_string(), "<repo>"));
    h
}
#[path = "common/terminal.rs"]
mod terminal;
use terminal::assert_same_tty;
use terminal::observe_tty;

use common::*;

const NOW: &str = "2026-11-30T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");

/// Three projects: alpha (tracker, channel, reference sources), beta
/// (another tracker key and a repo), gamma archived; and task t001.
const SETUP: &[&[&str]] = &[
    &["work", "project", "add", "alpha"],
    &["work", "project", "add", "beta"],
    &["work", "project", "add", "gamma"],
    &["work", "project", "source", "alpha", "tracker", "ABC-1"],
    &["work", "project", "source", "alpha", "tracker", "QQ-2"],
    &["work", "project", "source", "alpha", "chat", "#team"],
    &["work", "project", "source", "alpha", "tracker", "REF-1"],
    &["work", "project", "reference", "alpha", "REF-1"],
    &["work", "project", "source", "beta", "tracker", "QQ-1"],
    &["work", "project", "source", "beta", "repo", "example/beta"],
    &["work", "project", "source", "gamma", "tracker", "ABC-3"],
    &["work", "project", "archive", "gamma"],
    &[
        "work",
        "task",
        "Synthetic task",
        "--hours",
        "1",
        "--why",
        "synthetic",
    ],
];

fn saved_home(id: &'static str) -> Home {
    prepare_setup(&Setup {
        id,
        cli: SETUP,
        files: &[ZONE, PLAIN],
    })
}

#[test]
fn work_project_absorb_writes_natively() {
    strict(NOW);
    let h = saved_home("rust28absorb-saved");
    for (args, label) in [
        (
            &["work", "project", "absorb", "alpha", "t001"][..],
            "absorb named task",
        ),
        (
            &["work", "project", "absorb", "beta", "t999"],
            "absorb unknown task",
        ),
        (
            &["work", "project", "absorb", "t001"],
            "absorb task no match",
        ),
        (
            &["work", "project", "absorb", "ABC-7"],
            "absorb new tracker",
        ),
        (
            &["work", "project", "absorb", "ABC-1"],
            "absorb saved tracker",
        ),
        (
            &["work", "project", "absorb", "beta", "ABC-1"],
            "absorb named tracker",
        ),
        (
            &["work", "project", "absorb", "#team"],
            "absorb saved channel",
        ),
        (
            &["work", "project", "absorb", "alpha", "#C0SYN12"],
            "absorb new channel id",
        ),
        (&["work", "project", "absorb", "REF-1"], "absorb reference"),
        (&["work", "project", "absorb", "QQ-5"], "absorb tie"),
        (&["work", "project", "absorb", "XYZ-1"], "absorb no match"),
        (
            &["work", "project", "absorb", "nope", "ABC-1"],
            "absorb unknown project",
        ),
    ] {
        assert_same(&h, args, true, label);
    }
}

#[test]
fn work_project_absorb_without_projects() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "rust28absorb-none",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    for args in [
        &["work", "project", "absorb", "alpha", "t1234"][..],
        &["work", "project", "absorb", "alpha", "PROJ-12"],
    ] {
        assert_same(&h, args, true, "absorb no project");
    }
    let h = prepare_setup(&Setup {
        id: "rust28absorb-empty",
        cli: &[],
        files: &[ZONE, PLAIN, ("work/projects.yaml", "projects: {}\n")],
    });
    assert_same(
        &h,
        &["work", "project", "absorb", "t1234"],
        true,
        "absorb saved but empty",
    );
}

/// In a sealed folder the saved file is a Fernet token: compared by size.
#[test]
fn work_project_absorb_writes_a_sealed_folder() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "rust28absorb-sealed",
        cli: &[
            &["config", "set", "timezone", "Etc/UTC"],
            &["work", "project", "add", "alpha"],
            &["work", "project", "source", "alpha", "tracker", "ABC-1"],
        ],
        files: &[],
    });
    assert_same(
        &h,
        &["work", "project", "absorb", "ABC-7"],
        true,
        "absorb sealed",
    );
}

#[test]
fn work_project_absorb_beside_a_link_and_with_a_plugin() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "rust28absorb-url",
        cli: &[
            &["work", "project", "add", "alpha"],
            &[
                "work",
                "project",
                "source",
                "alpha",
                "url",
                "https://example.com/synthetic",
            ],
        ],
        files: &[ZONE, PLAIN],
    });
    assert_same(
        &h,
        &["work", "project", "absorb", "alpha", "ABC-2"],
        true,
        "absorb beside a saved link",
    );
    let h = prepare_setup(&Setup {
        id: "rust28absorb-plugin",
        cli: &[&["work", "project", "add", "alpha"]],
        files: &[ZONE, PLAIN, ("plugins.lock.json", "{\"plugins\": {}}\n")],
    });
    // rust-29n: a plugin lock no longer refuses; its merged policy decides
    // whether Python would read (here it would not).
    for reference in ["ABC-2", "example/repo"] {
        assert_same(
            &h,
            &["work", "project", "absorb", "alpha", reference],
            true,
            "absorb with a plugin lock",
        );
    }
    // A real plugin (its policy keeps business reading off, and its terms
    // redact the printed lines), with no Python to fall back on.
    let mut h = prepare_setup(&Setup {
        id: "rust29n-absorb-plugin-acme",
        cli: &[
            &["plugin", "add", "tests/fixtures/plugin-acme"],
            &["work", "project", "add", "alpha"],
        ],
        files: &[ZONE, PLAIN],
    });
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    for reference in ["ABC-2", "PROJECTZEBRA-12", "example/repo", "t1234"] {
        assert_same(
            &h,
            &["work", "project", "absorb", "alpha", reference],
            true,
            "absorb with an installed plugin",
        );
    }
}

#[test]
fn work_linkedin_since_line() {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "rust28absorb-linkedin",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    // This case compares date handling. The answering-model case uses a fixture server.
    with_env(&mut h, "CAREERBREW_LLM", "off");
    for since in ["soon", "2026-13-01", "2026-02-30", "26-01-01"] {
        assert_same(
            &h,
            &["work", "linkedin", "--since", since],
            true,
            "work.linkedin since",
        );
    }
    // A valid date: the usual run, native since rust-28 (#452).
    assert_same(
        &h,
        &["work", "linkedin", "--since", "2026-09-01"],
        true,
        "work.linkedin valid since",
    );
}

/// rust-28n: alpha and beta (a saved repo example/beta, a saved sign-in
/// link), compared with Python; the native side may not call Python.
const LINKS: &[&[&str]] = &[
    &["work", "project", "add", "alpha"],
    &["work", "project", "add", "beta"],
    &["work", "project", "source", "beta", "repo", "example/beta"],
    &[
        "work",
        "project",
        "source",
        "alpha",
        "url",
        "https://teams.microsoft.com/l/saved",
    ],
];

#[test]
fn work_project_absorb_links_files_and_repos_natively() {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "rust28absorb-links",
        cli: LINKS,
        files: &[ZONE, PLAIN],
    });
    h.env.push((
        "CAREERBREW_NATIVE_PYTHON".to_owned(),
        "/nonexistent/python".to_owned(),
    ));
    for args in [
        &[
            "work",
            "project",
            "absorb",
            "alpha",
            "https://example.com/page",
        ][..],
        &["work", "project", "absorb", "https://example.com/other"],
        &[
            "work",
            "project",
            "absorb",
            "alpha",
            "https://github.example.com/pages/demo/issues/42/report.html?q=1#section",
        ],
        &[
            "work",
            "project",
            "absorb",
            "https://github.com/example/beta/pull/12/files",
        ],
        &[
            "work",
            "project",
            "absorb",
            "alpha",
            "https://github.com/example/alpha",
        ],
        &[
            "work",
            "project",
            "absorb",
            "alpha",
            "https://docs.google.com/document/d/SYNDOC1/edit",
        ],
        &[
            "work",
            "project",
            "absorb",
            "alpha",
            "https://synthetic.slack.com/archives/C0SYN99/p123",
        ],
        &[
            "work",
            "project",
            "absorb",
            "alpha",
            "https://teams.microsoft.com/l/synthetic",
        ],
        &[
            "work",
            "project",
            "absorb",
            "https://teams.microsoft.com/l/saved",
        ],
        &[
            "work",
            "project",
            "absorb",
            "https://synthetic.slack.com/other",
        ],
        &[
            "work",
            "project",
            "absorb",
            "alpha",
            "tests/fixtures/rust28e/import-new.csv",
        ],
        &["work", "project", "absorb", "beta", "example/gamma"],
        &["work", "project", "absorb", "example/beta"],
        &["work", "project", "absorb", "alpha", "ABC-2"],
        &["work", "project", "absorb", "nope", "https://example.com/x"],
        // rust-29n: a ref `detect` cannot tell prints its `ReadError` line.
        &["work", "project", "absorb", "alpha", "no-such-file-here"],
    ] {
        assert_same(&h, args, true, "absorb link");
    }
    assert_refused(
        &h,
        &["work", "project", "absorb", "alpha", "https://[::1]/x"],
        "absorb a bracketed host",
    );
}

/// #697: on a terminal the console script captures the binary's output, so
/// the binary must read `CAREERBREW_NATIVE_STDOUT_TTY`. A tracker key is
/// read on a terminal (here: no connector, so Python notes the error), never
/// stored as "ref only"; a task id is still served natively.
#[test]
fn work_project_absorb_on_a_terminal_through_the_console_script() {
    strict(NOW);
    let h = saved_home("rust28absorb-tty");
    let read = ["work", "project", "absorb", "ABC-7"];
    let want = observe_tty(&h, &read, &Side::Python);
    assert!(
        !want.stdout.contains("reading business data is off"),
        "{}",
        want.stdout
    );
    // No jira connector: the reason is recorded, as Python records it.
    assert_eq!(
        observe_tty(&h, &read, &Side::Native),
        want,
        "absorb a tracker key on a terminal"
    );
    assert_same_tty(
        &h,
        &["work", "project", "absorb", "alpha", "t001"],
        "absorb a task on a terminal",
    );
}

/// test_issue_309 (#452): `work project source` saves each ref in its
/// canonical form and compares the next add with it; it refuses an item
/// link added as a repository; `absorb` saves a channel id without its
/// `#`. Each case matches Python, then runs natively with no Python to
/// fall back on.
#[test]
fn work_project_source_saves_and_compares_canonical_refs_natively() {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "rust29n-source-canonical",
        cli: &[&["work", "project", "add", "billing"]],
        files: &[ZONE, PLAIN],
    });
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    let projects = h.data.join("work/projects.yaml");
    let saved = || std::fs::read_to_string(&projects).unwrap();
    // The events say what ran, never the project or the ref.
    fn content_free(events: &[String], raw: &str) {
        assert!(
            events
                .iter()
                .all(|row| !row.contains("billing") && !row.contains(raw)),
            "{events:?}"
        );
    }
    for (kind, raw, norm, stored) in [
        (
            "tracker",
            "https://jira.example.com/browse/PROJ-7",
            "PROJ-7",
            "PROJ-7",
        ),
        (
            "repo",
            "https://github.com/acme/billing/tree/main/src",
            "acme/billing",
            "acme/billing",
        ),
        ("chat", "#C0123", "C0123", "C0123"),
        ("chat", "#billing-eng", "#billing-eng", "'#billing-eng'"),
    ] {
        let add = ["work", "project", "source", "billing", kind, raw];
        assert_same(&h, &add, true, "source add");
        let added = observe(&h, &add, &Side::Native);
        assert_eq!(added.code, Some(0), "{raw}");
        assert_eq!(
            added.stdout,
            format!("source added to billing: {kind} {raw}\n")
        );
        assert!(
            added
                .events
                .iter()
                .any(|row| row.contains("event\": \"work.project\"")
                    && row.contains("action\": \"source\"")),
            "{:?}",
            added.events
        );
        content_free(&added.events, raw);
        let yaml = saved();
        assert!(
            yaml.contains(&format!(
                "    sources:\n    - kind: {kind}\n      ref: {stored}\n      checked_at: null\n      status: ''\n    tasks: []\n"
            )),
            "{raw}: {yaml}"
        );
        // The canonical ref names the same source: refused, nothing saved.
        let again = ["work", "project", "source", "billing", kind, norm];
        let refused = observe_current(&h, &again, &Side::Native);
        assert_eq!(refused.code, Some(2), "{norm}");
        assert_eq!(
            refused.stdout,
            format!("error: {kind} {norm} is already a source of billing\n")
        );
        assert_eq!(saved(), yaml, "a refused add writes nothing");
    }
    let item = [
        "work",
        "project",
        "source",
        "billing",
        "repo",
        "https://github.com/acme/billing/pull/41",
    ];
    assert_same(&h, &item, true, "item link as a repository");
    let refused = observe(&h, &item, &Side::Native);
    assert_eq!(refused.code, Some(2));
    assert_eq!(
        refused.stdout,
        "error: source link has kind url, not repo; use work project source <name> url <ref>\n"
    );
    assert!(saved().contains("    sources: []\n"), "{}", saved());
    content_free(&refused.events, "acme");
    let absorb = ["work", "project", "absorb", "billing", "#C0123"];
    assert_same(&h, &absorb, true, "absorb a channel id");
    let absorbed = observe(&h, &absorb, &Side::Native);
    assert_eq!(absorbed.code, Some(0));
    assert_eq!(
        absorbed.stdout,
        "absorbed chat C0123 into billing\nnote: reading business data is off here: stored the ref and date only (run it in your terminal, or a plugin sets agent_may_read_business)\n"
    );
    assert!(
        saved().contains("    - kind: chat\n      ref: C0123\n"),
        "{}",
        saved()
    );
}
