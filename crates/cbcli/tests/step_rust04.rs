//! rust-04 native handlers (`src/steps/rust04.rs`): parity with the Python
//! CLI in fresh synthetic homes for "draft.route", "draft.judge" and
//! "privacy.scan" (the `--file` draft form), plus the cases the native
//! binary must refuse and negative controls.
mod common;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";

/// Two synthetic support channels and one open thread.
const DIRECTORY: &str = r#"{"channels": [
  {"id": "C100", "owns": ["database", "deploy access"], "members": ["U1", "alex"]},
  {"id": "C200", "owns": ["network"], "members": ["U2"]}
],
"threads": [{"channel": "C100", "url": "t-0001", "text": "Need database access for the synthetic team"}]}
"#;

/// The same channels with no `threads` key (`setdefault` adds it).
const NO_THREADS: &str =
    r#"{"channels": [{"id": "C100", "owns": ["database"], "members": ["U1"]}]}"#;

/// A thread whose url is not a string: `--json` prints it as JSON.
const ODD_URL: &str = r#"{"channels": [{"id": "C100", "owns": ["database"]}], "threads": [{"channel": "C100", "url": 42, "text": "database"}]}"#;

const FILES: &[(&str, &str)] = &[
    ("inputs/directory.json", DIRECTORY),
    ("inputs/no-threads.json", NO_THREADS),
    ("inputs/odd-url.json", ODD_URL),
    ("inputs/not-a-list.json", r#"{"channels": {"id": "C100"}}"#),
    (
        "inputs/duplicate-id.json",
        r#"{"channels": [{"id": "C1"}, {"id": "C1"}]}"#,
    ),
    (
        "inputs/bad-members.json",
        r#"{"channels": [{"id": "C1", "members": ["U1", 2]}]}"#,
    ),
    ("inputs/a-list.json", "[1, 2]"),
    // Python reads these differently or not at all: refused.
    ("inputs/invalid.json", "{\"channels\": [\n"),
    (
        "inputs/float.json",
        r#"{"channels": [], "threads": [{"url": 1.5}]}"#,
    ),
    (
        "inputs/twice.json",
        r#"{"channels": [], "channels": [{"id": "C1"}]}"#,
    ),
    (
        "inputs/nan.json",
        r#"{"channels": [], "threads": [{"url": NaN}]}"#,
    ),
    (
        "inputs/ask-link.txt",
        "I need access to the database, permission denied\n",
    ),
    (
        "inputs/ask-open.txt",
        "Request: grant network access please\n",
    ),
    ("inputs/ask-none.txt", "Lunch at noon?\n"),
    (
        "inputs/ask-unknown.txt",
        "I need access to the billing role\n",
    ),
    (
        "inputs/ask-cr.txt",
        "I need access to the database\r\npermission denied\r\n",
    ),
    (
        "inputs/draft-ok.txt",
        "Hi <@U1>, requesting database access\n",
    ),
    ("inputs/draft-name.txt", "cc @sam we need database access\n"),
    (
        "inputs/draft-member.txt",
        "cc @alex we need\tdatabase access\n",
    ),
    ("inputs/draft-off.txt", "Weekly synthetic notes\n"),
];

fn path(home: &Home, name: &str) -> String {
    format!("{}/inputs/{name}", home.data.display())
}

fn home() -> Home {
    prepare_setup(&Setup {
        id: "draft-inputs",
        cli: &[],
        files: FILES,
    })
}

fn same(home: &Home, args: &[String], must_serve: bool, label: &str) -> bool {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    assert_same(home, &args, must_serve, label)
}

fn route(home: &Home, ask: &str, directory: &str, extra: &[&str]) -> Vec<String> {
    let mut argv = vec![
        "draft".to_owned(),
        "route".to_owned(),
        "--ask".to_owned(),
        path(home, ask),
        "--directory".to_owned(),
        path(home, directory),
    ];
    argv.extend(extra.iter().map(|s| (*s).to_owned()));
    argv
}

fn judge(home: &Home, draft: &str, channel: &str, directory: &str, extra: &[&str]) -> Vec<String> {
    let mut argv = vec![
        "draft".to_owned(),
        "judge".to_owned(),
        "--draft".to_owned(),
        path(home, draft),
        "--channel".to_owned(),
        channel.to_owned(),
        "--directory".to_owned(),
        path(home, directory),
    ];
    argv.extend(extra.iter().map(|s| (*s).to_owned()));
    argv
}

#[test]
fn draft_route_matches_python() {
    strict(NOW);
    let home = home();
    for ask in [
        "ask-link.txt",
        "ask-open.txt",
        "ask-none.txt",
        "ask-unknown.txt",
        "missing.txt",
    ] {
        for extra in [
            &[][..],
            &["--json"],
            &["--teammate", "U1"],
            &["--teammate", "U9", "--json"],
        ] {
            let args = route(&home, ask, "directory.json", extra);
            same(&home, &args, true, "draft.route");
        }
    }
    // Directory shapes: `setdefault`, a JSON url, every `AccessError`, and
    // a missing file.
    for directory in [
        "no-threads.json",
        "odd-url.json",
        "not-a-list.json",
        "duplicate-id.json",
        "bad-members.json",
        "a-list.json",
        "missing.json",
    ] {
        let args = route(&home, "ask-link.txt", directory, &["--json"]);
        same(&home, &args, true, "draft.route");
    }
    let args = route(&home, "ask-link.txt", "no-threads.json", &[]);
    same(&home, &args, true, "draft.route");
}

#[test]
fn draft_judge_matches_python() {
    strict(NOW);
    let home = home();
    let cases: [(&str, &str, &[&str]); 9] = [
        ("draft-ok.txt", "C100", &[]),
        ("draft-ok.txt", "C200", &[]),
        ("draft-ok.txt", "C999", &[]),
        ("draft-ok.txt", "C100", &["--new-thread"]),
        ("draft-name.txt", "C100", &[]),
        ("draft-member.txt", "C100", &[]),
        ("draft-off.txt", "C100", &["--new-thread"]),
        ("missing.txt", "C100", &[]),
        ("draft-member.txt", "C200", &["--new-thread"]),
    ];
    for (draft, channel, extra) in cases {
        let args = judge(&home, draft, channel, "directory.json", extra);
        same(&home, &args, true, "draft.judge");
    }
    for directory in ["no-threads.json", "duplicate-id.json", "missing.json"] {
        let args = judge(&home, "draft-ok.txt", "C100", directory, &["--new-thread"]);
        same(&home, &args, true, "draft.judge");
    }
}

#[test]
fn draft_commands_refuse_what_they_cannot_match() {
    strict(NOW);
    let home = home();
    let mut cases = Vec::new();
    for directory in ["invalid.json", "float.json", "twice.json", "nan.json"] {
        cases.push(route(&home, "ask-link.txt", directory, &["--json"]));
        cases.push(judge(&home, "draft-ok.txt", "C100", directory, &[]));
    }
    // Universal newlines would rewrite the carriage returns.
    cases.push(route(&home, "ask-cr.txt", "directory.json", &[]));
    // A path `expanduser` would change.
    let mut tilde = route(&home, "ask-link.txt", "directory.json", &[]);
    tilde[3] = "~/synthetic-ask.txt".to_owned();
    cases.push(tilde);
    for args in &cases {
        let argv: Vec<&str> = args.iter().map(String::as_str).collect();
        let direct = observe(&home, &argv, &Side::Native);
        assert_eq!(direct.code, Some(64), "{args:?} must refuse");
        same(&home, args, false, "draft.route");
    }
    // A missing required flag: argparse's usage error, worded natively.
    let ask = path(&home, "ask-link.txt");
    let missing = observe(&home, &["draft", "route", "--ask", &ask], &Side::Native);
    assert_eq!(missing.code, Some(2));
}

// ---------- "privacy.scan" --file ----------

/// Writes a draft outside the data root, in the live home and in the copy
/// every run restores, and returns its path.
fn outside(home: &Home, name: &str, bytes: &[u8]) -> String {
    let snap = home
        .home
        .parent()
        .unwrap()
        .with_file_name("snap")
        .join("home");
    for dir in [&home.home, &snap] {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
    format!("{}/{name}", home.home.display())
}

fn scan_home() -> (Home, Vec<String>) {
    let home = prepare_setup(&Setup {
        id: "scan-drafts",
        cli: &[],
        files: &[("inputs/inside.md", "Synthetic notes\n")],
    });
    let root = home.data.display().to_string();
    let resolved = home.data.canonicalize().unwrap().display().to_string();
    let drafts: Vec<(&str, Vec<u8>)> = vec![
        ("clean.md", b"Synthetic notes for the team\n".to_vec()),
        ("private.md", b"see private/work/notes.md\n".to_vec()),
        (
            "system.md",
            b"/private/tmp/x and (/private/var/y) and /private/etc/z\n".to_vec(),
        ),
        ("glued.md", b"x/private/tmp/y\n".to_vec()),
        ("word.md", b"aprivate/x and private/ alone\n".to_vec()),
        ("twice.md", b"private/private/x\n".to_vec()),
        ("crlf.md", b"line one\r\n(private/tmp\r\nend\r".to_vec()),
        ("root.md", format!("data at {root}/day\n").into_bytes()),
        ("resolved.md", format!("data at {resolved}\n").into_bytes()),
        ("binary.md", vec![0x66, 0xff, 0xfe, 0x0a]),
        ("empty.md", Vec::new()),
    ];
    let paths = drafts
        .iter()
        .map(|(name, bytes)| outside(&home, name, bytes))
        .collect();
    (home, paths)
}

fn scan(files: &[&str], extra: &[&str]) -> Vec<String> {
    let mut argv = vec!["privacy".to_owned(), "scan".to_owned()];
    for file in files {
        argv.push("--file".to_owned());
        argv.push((*file).to_owned());
    }
    argv.extend(extra.iter().map(|s| (*s).to_owned()));
    argv
}

#[test]
fn privacy_scan_files_matches_python() {
    strict(NOW);
    let (home, drafts) = scan_home();
    let inside = format!("{}/inputs/inside.md", home.data.display());
    for draft in &drafts {
        same(&home, &scan(&[draft], &[]), true, "privacy.scan");
    }
    same(&home, &scan(&[&inside], &[]), true, "privacy.scan");
    let all: Vec<&str> = drafts.iter().map(String::as_str).collect();
    same(&home, &scan(&all, &[]), true, "privacy.scan");
    same(
        &home,
        &scan(&[&drafts[0], &drafts[0], &inside], &["--show"]),
        true,
        "privacy.scan",
    );
    same(
        &home,
        &scan(&[&drafts[1]], &["--show"]),
        true,
        "privacy.scan",
    );
    // A relative path, read from the repo root both sides run in.
    same(&home, &scan(&["LICENSE"], &[]), true, "privacy.scan");
}

/// A plugin's sensitive terms reach the leak guard, and no output repeats one.
#[test]
fn privacy_scan_finds_a_plugin_term() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "scan-plugin-term",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    let cases = [
        ("term.md", "notes on PROJECTZEBRA\n", 1, "1 finding(s)"),
        ("no-term.md", "notes on the team\n", 0, "0 finding(s)"),
    ];
    for (name, text, code, count) in cases {
        let draft = outside(&home, name, text.as_bytes());
        let args = ["privacy", "scan", "--file", draft.as_str()];
        // `compare_live` holds Python and Rust to the same answer.
        let (got, served) = compare_live(&home, &args, true, "privacy.scan");
        assert!(served);
        assert_eq!(got.code, Some(code), "{name}: {}", got.stdout);
        assert!(got.stdout.contains(count), "{name}: {}", got.stdout);
        assert!(!got.stdout.contains("PROJECTZEBRA"), "{name}");
        assert!(got.events.iter().all(|row| !row.contains("PROJECTZEBRA")));
    }
}

/// Drafts that are not plain ASCII, odd spellings of a path, a missing
/// draft and a mix of `--file` with repo options answer as Python does.
#[test]
fn privacy_scan_of_ordinary_drafts_matches_python() {
    strict(NOW);
    let (home, drafts) = scan_home();
    let accent = outside(
        &home,
        "accent.md",
        "caf\u{e9} notes \u{2014} \u{1f600}\n".as_bytes(),
    );
    let wide = outside(&home, "wide.md", "\u{ff50}rivate/x\n".as_bytes());
    let joined = outside(&home, "r\u{e9}sum\u{e9}.md", "\u{e9}private/x\n".as_bytes());
    let missing = format!("{}/missing.md", home.home.display());
    let doubled = drafts[0].replacen('/', "//", 1);
    let cases = vec![
        scan(&[&missing], &[]),
        scan(&[&drafts[0], &missing], &[]),
        scan(&[&accent], &[]),
        scan(&[&wide], &[]),
        scan(&[&joined], &[]),
        scan(&["~/clean.md"], &[]),
        scan(&[&doubled], &[]),
        scan(&[&drafts[0]], &["--staged"]),
        scan(&[&drafts[0]], &["--repo", "."]),
        scan(&[&drafts[0]], &["--show"]),
    ];
    for args in &cases {
        same(&home, args, true, "privacy.scan");
    }
}

/// `--show` writes each matched text to the terminal, after its line.
#[test]
fn privacy_scan_show_on_a_terminal_matches_python() {
    strict(NOW);
    let (home, drafts) = scan_home();
    let args = scan(&[&drafts[1]], &["--show"]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    assert_same_tty(&home, &args, "privacy.scan");
}

/// Negative control for the scan: a clean draft and a leaking one differ
/// in output, exit code and event status.
#[test]
fn the_scan_comparison_detects_a_planted_difference() {
    strict(NOW);
    let (home, drafts) = scan_home();
    let clean = scan(&[&drafts[0]], &[]);
    let leak = scan(&[&drafts[1]], &[]);
    let clean: Vec<&str> = clean.iter().map(String::as_str).collect();
    let leak: Vec<&str> = leak.iter().map(String::as_str).collect();
    let a = observe(&home, &clean, &Side::Native);
    let b = observe(&home, &leak, &Side::Python);
    assert_eq!((a.code, b.code), (Some(0), Some(1)));
    assert_ne!(a.stdout, b.stdout);
    assert_ne!(a.events, b.events);
    assert!(b.stdout.contains("mentions-private-path"));
}

/// Negative control: the comparison sees a real difference. Two asks route
/// to different channels, and a failing judge exits 1 where a passing one
/// exits 0.
#[test]
fn the_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = home();
    let link = route(&home, "ask-link.txt", "directory.json", &[]);
    let open = route(&home, "ask-open.txt", "directory.json", &[]);
    let link: Vec<&str> = link.iter().map(String::as_str).collect();
    let open: Vec<&str> = open.iter().map(String::as_str).collect();
    let a = observe(&home, &link, &Side::Native);
    let b = observe(&home, &open, &Side::Python);
    assert_ne!(a.stdout, b.stdout);
    assert!(a
        .stdout
        .starts_with("access route: link the open thread t-0001 in C100"));
    let pass = judge(&home, "draft-ok.txt", "C100", "directory.json", &[]);
    let fail = judge(&home, "draft-ok.txt", "C200", "directory.json", &[]);
    let pass: Vec<&str> = pass.iter().map(String::as_str).collect();
    let fail: Vec<&str> = fail.iter().map(String::as_str).collect();
    let passed = observe(&home, &pass, &Side::Native);
    let failed = observe(&home, &fail, &Side::Python);
    assert_eq!((passed.code, failed.code), (Some(0), Some(1)));
    assert_ne!(passed.events, failed.events);
}

// ---------- wave 10b: approvals request, data edit, secret set ----------

fn wave_home() -> Home {
    prepare_setup(&Setup {
        id: "wave10b",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("goals.yaml", "long_term: []\n"),
            ("work/notes.md", "synthetic\n"),
        ],
    })
}

/// "approvals.request" with a blank title: an error line, exit 2 and one
/// `cli.error` row. A real title is in `step_inputs.rs`.
#[test]
fn approvals_request_blank_title_matches_python() {
    strict(NOW);
    let home = wave_home();
    for title in ["", " ", "\t \n"] {
        assert_same(
            &home,
            &["approvals", "request", title],
            true,
            "approvals.request",
        );
    }
    assert_same(
        &home,
        &["approvals", "request", " ", "--detail", "d", "--by", "x"],
        true,
        "approvals.request",
    );
}

/// The blank title error goes through the privacy filter: a private word in
/// the line is hidden on both sides.
#[test]
fn approvals_request_blank_title_hides_a_private_term() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "blank-title-term",
        cli: &[],
        files: &[(".plaintext", ""), ("sensitive-terms.txt", "approval\n")],
    });
    let args = ["approvals", "request", " "];
    assert_same(&home, &args, true, "blank title with a term");
    let native = observe(&home, &args, &Side::Native);
    assert_eq!(
        native.stdout,
        "error: an [REDACTED] request needs a title\n"
    );
}

/// "data.edit": a missing file, a folder, a file under a file, and an
/// existing file with no terminal; odd names must refuse.
#[test]
fn data_edit_without_a_terminal_matches_python() {
    strict(NOW);
    let home = wave_home();
    for name in [
        "missing.yaml",
        "work",
        "work/missing.md",
        "goals.yaml/x",
        "goals.yaml",
        "work/notes.md",
    ] {
        assert_same(&home, &["data", "edit", name], true, "data.edit");
    }
    for name in [
        "./goals.yaml",
        "../goals.yaml",
        "work//notes.md",
        "/etc/hosts",
        "",
    ] {
        let argv = ["data", "edit", name];
        assert_eq!(
            observe(&home, &argv, &Side::Native).code,
            Some(64),
            "{name:?}"
        );
        assert_same(&home, &argv, false, "data.edit");
    }
}

/// A wave home whose `$EDITOR` is a shell script that edits `$1`.
fn edit_home(script: &str) -> Home {
    let mut home = wave_home();
    let path = home._dir.path().join("editor.sh");
    std::fs::write(&path, script).unwrap();
    with_env(
        &mut home,
        "EDITOR",
        &format!("/bin/sh '{}'", path.display()),
    );
    home
}

/// "data.edit" in a terminal: the saved file, the line and the events.
#[test]
fn data_edit_in_a_terminal_matches_python() {
    strict(NOW);
    for (script, file) in [
        ("printf 'long_term: [a]\\n' > \"$1\"\n", "goals.yaml"),
        (
            "printf 'long_term: []\\r\\nx: 1\\r\\n' > \"$1\"\n",
            "goals.yaml",
        ),
        ("printf 'more\\n' >> \"$1\"\n", "work/notes.md"),
        ("exit 0\n", "work/notes.md"),
    ] {
        assert_same_tty(&edit_home(script), &["data", "edit", file], "data.edit");
    }
}

/// An editor that cannot start gives Python's error line.
#[test]
fn data_edit_with_a_missing_editor_matches_python() {
    strict(NOW);
    let mut home = wave_home();
    with_env(&mut home, "EDITOR", "careerbrew-no-such-editor --wait");
    assert_same_tty(&home, &["data", "edit", "goals.yaml"], "data.edit");
}

/// A failed editor or an unreadable edit saves nothing on either side, and no
/// plaintext copy of the record stays under `.edit/`.
#[test]
fn data_edit_that_saves_nothing_matches_python() {
    strict(NOW);
    for (script, code) in [
        ("printf 'changed\\n' > \"$1\"\nexit 3\n", 1),
        ("printf 'a: [\\n' > \"$1\"\n", 2),
    ] {
        let home = edit_home(script);
        let args = ["data", "edit", "goals.yaml"];
        let python = observe_tty(&home, &args, &Side::Python);
        let native = observe_tty(&home, &args, &Side::Native);
        assert_eq!(native.code, Some(code), "{native:?}");
        assert_ne!(python.code, Some(0), "{python:?}");
        let saved = std::fs::read_to_string(home.data.join("goals.yaml")).unwrap();
        assert_eq!(saved, "long_term: []\n");
        let left = std::fs::read_dir(home.data.join(".edit")).unwrap().count();
        assert_eq!(left, 0, "{native:?}");
    }
}

/// The saved line names the file, so a sensitive term in the name is redacted
/// as Python redacts it.
#[test]
fn data_edit_redacts_the_saved_line_like_python() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "data-edit-redacted-name",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "plugins.lock.json",
                r#"{"plugins": {"demo": {"origin": "plugin:demo"}}}"#,
            ),
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\nsensitive_terms: terms.txt\n",
            ),
            ("plugins/demo/terms.txt", "Cinderholt\n"),
            ("work/Cinderholt.md", "synthetic\n"),
        ],
    });
    with_env(&mut home, "EDITOR", "true");
    let args = ["data", "edit", "work/Cinderholt.md"];
    assert_same_tty(&home, &args, "data.edit");
}

/// "secret.set" from a pipe: the refusal line and exit 3, nothing stored.
#[test]
fn secret_set_from_a_pipe_matches_python() {
    strict(NOW);
    let home = wave_home();
    assert_same(
        &home,
        &["secret", "set", "synthetic-service"],
        true,
        "secret.set",
    );
}

/// With terms to redact, the wave-10b lines come out as Python's `say`
/// writes them.
#[test]
fn wave10b_redacts_as_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "wave10b-redact",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "sensitive-terms.txt",
                "approval\ndata file\nread a secret\n",
            ),
        ],
    });
    for argv in [
        &["approvals", "request", " "][..],
        &["data", "edit", "missing.yaml"],
        &["secret", "set", "synthetic-service"],
    ] {
        assert_same(&home, argv, true, "wave10b terms");
        let native = observe(&home, argv, &Side::Native);
        assert!(native.stdout.contains("[REDACTED]"), "{}", native.stdout);
    }
}

/// With a profile and a terms list, `draft` lines are redacted and `draft
/// route --json` stays as `print` writes it.
#[test]
fn draft_commands_redact_as_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "draft-redact",
        cli: &[],
        files: &[
            ("inputs/directory.json", DIRECTORY),
            (
                "inputs/ask-link.txt",
                "I need access to the database, permission denied\n",
            ),
            ("inputs/draft-name.txt", "cc @sam we need database access\n"),
            ("profile.yaml", "name: Synthetic Person\nemployer: C100\n"),
            ("sensitive-terms.txt", "t-0001\ndraft\nbreaks\n"),
        ],
    });
    for args in [
        route(&home, "ask-link.txt", "directory.json", &[]),
        judge(&home, "draft-name.txt", "C100", "directory.json", &[]),
        judge(&home, "missing.txt", "C100", "directory.json", &[]),
    ] {
        same(&home, &args, true, "draft terms");
        let argv: Vec<&str> = args.iter().map(String::as_str).collect();
        let native = observe(&home, &argv, &Side::Native);
        assert!(native.stdout.contains("[REDACTED]"), "{}", native.stdout);
    }
    let json = route(&home, "ask-link.txt", "directory.json", &["--json"]);
    same(&home, &json, true, "draft.route --json terms");
}

/// `privacy scan --file` with terms: one line per match with its line and
/// kind, a path finding beside it, and `--show` left to Python.
#[test]
fn privacy_scan_reports_terms_as_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "scan-terms",
        cli: &[],
        files: &[
            ("profile.yaml", "name: Synthetic Person\n"),
            ("sensitive-terms.txt", "zebrafish\nZebraFish\nsee each\n"),
        ],
    });
    let hits = outside(
        &home,
        "hits.md",
        b"Synthetic Person here\nz3brafish and prezebrafishes, zebra\nfish\nsee private/notes\nzebrafish zebrafish\n",
    );
    let clean = outside(&home, "clean.md", b"Synthetic notes\n");
    for args in [
        scan(&[&hits], &[]),
        scan(&[&hits, &clean, &hits], &[]),
        scan(&[&clean], &[]),
        scan(&[&clean], &["--show"]),
    ] {
        same(&home, &args, true, "privacy.scan terms");
    }
    let shown = scan(&[&hits], &["--show"]);
    // With no terminal both sides refuse to print the matched text.
    same(
        &home,
        &shown,
        true,
        "privacy.scan --show without a terminal",
    );
}

/// Negative control: a missing and an existing data file differ in output.
#[test]
fn the_data_edit_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = wave_home();
    let a = observe(&home, &["data", "edit", "missing.yaml"], &Side::Native);
    let b = observe(&home, &["data", "edit", "goals.yaml"], &Side::Python);
    assert_eq!((a.code, b.code), (Some(1), Some(1)));
    assert_ne!(a.stdout, b.stdout);
}

#[test]
fn a_plugin_home_is_served() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "guard-04-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[(".plaintext", "")],
    });
    let args = ["secret", "set", "synthetic-service"];
    assert!(assert_same(&home, &args, true, "plugin home"));
}

#[cfg(target_os = "linux")]
#[test]
fn secret_set_uses_the_controlling_terminal_without_echoing() {
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::Duration;
    use wait_timeout::ChildExt;

    let mut home = prepare_setup(&Setup {
        id: "interactive-secret",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    fake_tools(
        &mut home,
        &[(
            "security",
            r#"
test "$#" = 1 && test "$1" = "-i" || exit 2
IFS= read -r line || exit 3
test "$line" = "add-generic-password -U -s synth-service -a synth-user -w fixture-only-value"
"#,
        )],
    );
    let args = ["secret", "set", "synth-service"];
    let read_terminal = |mut command: Command, code, answer| {
        common::restore(&home);
        let (mut master, slave) = terminal_pair();
        command
            .env("USER", "synth-user")
            .stdin(slave.try_clone().unwrap())
            .stdout(slave.try_clone().unwrap())
            .stderr(Stdio::from(slave.try_clone().unwrap()));
        // SAFETY: this closure calls only async-signal-safe libc operations on
        // the child's stdin to give it the synthetic terminal.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command.spawn().unwrap();
        drop(command);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            // SAFETY: tcgetattr initializes the termios for the open PTY.
            let mut attrs = unsafe { std::mem::zeroed::<libc::termios>() };
            assert_eq!(unsafe { libc::tcgetattr(slave.as_raw_fd(), &mut attrs) }, 0);
            if attrs.c_lflag & libc::ECHO == 0 {
                break;
            }
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the secret prompt did not disable terminal echo");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        master.write_all(b"fixture-only-value\n").unwrap();
        drop(slave);
        let status = child.wait_timeout(Duration::from_secs(5)).unwrap();
        if status.is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
        assert_eq!(status.and_then(|status| status.code()), Some(code));
        let mut output = String::new();
        if let Err(error) = master.read_to_string(&mut output) {
            assert_eq!(error.raw_os_error(), Some(libc::EIO));
        }
        assert!(output.contains("value for synth-service (input hidden): "));
        assert!(output.contains(answer), "{output:?}");
        assert!(!output.contains("fixture-only-value"));
        let events: Vec<_> = std::fs::read_to_string(home.data.join("logs/events.jsonl"))
            .unwrap()
            .lines()
            .map(common::normalize)
            .collect();
        let mut files = Vec::new();
        common::walk(&home.data, &home.data, &mut files);
        files.sort();
        (output, events, files)
    };

    let compare = |code, answer| {
        let mut native = Command::new(BIN);
        base(&mut native, &home);
        native.args(args);
        let got = read_terminal(native, code, answer);
        // Recorded replay has no Python. The regular hosted suite runs both.
        if common::repo().join(".venv/bin/python").is_file() {
            let mut python = common::python(&home, &args);
            python.env("CAREERBREW_NATIVE", "off");
            assert_eq!(got, read_terminal(python, code, answer));
        }
    };
    compare(0, "stored as keychain:synth-service");

    let saved = home._dir.path().join("snap/data");
    let plugin = saved.join("plugins/acme");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: acme\nversion: '1'\npolicy:\n  secret_backends: [op]\n",
    )
    .unwrap();
    std::fs::write(
        saved.join("plugins.lock.json"),
        r#"{"plugins":{"acme":{}}}"#,
    )
    .unwrap();
    compare(
        2,
        "secret backend keychain is not allowed by plugin policy (allowed: ['op'])",
    );
}

/// "metrics.time-saved", "time.baseline" and "checklist" in a used home: a
/// data folder named with a trailing slash and hand-typed half minutes.
#[test]
fn time_commands_in_a_used_home_match_python() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "time-used",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\ntime_baseline_pm_update: 12.5\ntime_baseline_standup: 7.5\n",
            ),
            (
                "logs/events.jsonl",
                "{\"event\": \"cli.run\", \"status\": \"ok\", \"saves\": \"pm_update\", \"ms\": 4000, \"ts\": \"2026-11-17T10:00:00Z\"}\n",
            ),
        ],
    });
    let slashed = format!("{}/", home.data.display());
    with_env(&mut home, "CAREERBREW_HOME", &slashed);
    for args in [
        &["metrics", "time-saved"][..],
        &["metrics", "time-saved", "--json"],
        &["checklist"],
        &["time", "baseline", "inbox", "9"],
    ] {
        assert_same(&home, args, true, "time commands");
    }
}
