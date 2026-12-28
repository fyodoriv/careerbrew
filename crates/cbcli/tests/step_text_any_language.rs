//! #3083: drafts, plugin names, project names and signals take text in any
//! language. One table of texts runs through each command; no row may be
//! refused (exit 64). Native program only (`docs/rust-migration.md`).
mod common;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PLAIN: (&str, &str) = (".plaintext", "");
const PASS: &str = "tag=5,ask=5,facts=4,voice=4,links=5,value=5,duplicate=5";

/// The table of the issue: the label, then the text.
const TEXTS: [(&str, &str); 8] = [
    ("curly quote", "it’s “here”"),
    ("long dash", "a — b"),
    ("emoji", "done 🎉"),
    ("José", "José"),
    ("Nestlé", "Nestlé"),
    ("Cyrillic", "Привет"),
    ("tab", "a\tb"),
    ("Windows line end", "a\r\nb"),
];

fn home_of(id: &'static str) -> Home {
    strict(NOW);
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[PLAIN, ZONE],
    })
}

/// One run on the home as it is: the exit code, then stdout and stderr.
fn run(home: &Home, terminal: bool, args: &[&str]) -> (i32, String) {
    let mut command = native_command(home, args);
    if terminal {
        command.env("CAREERBREW_NATIVE_STDOUT_TTY", "1");
    }
    let done = command.output().unwrap();
    let mut said = String::from_utf8_lossy(&done.stdout).into_owned();
    said.push_str(&String::from_utf8_lossy(&done.stderr));
    (done.status.code().unwrap_or(-1), said)
}

fn ok(home: &Home, args: &[&str]) -> String {
    let (code, said) = run(home, false, args);
    assert_eq!(code, 0, "{args:?}: {said}");
    said
}

fn write(home: &Home, name: &str, text: &str) -> String {
    let path = home.home.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path.to_str().unwrap().to_owned()
}

/// The blank space of a row: the tab and Windows rows also use theirs between
/// the tokens of a file.
fn space(label: &str) -> &'static str {
    match label {
        "tab" => "\t",
        "Windows line end" => "\r\n",
        _ => " ",
    }
}

const ROUTE: &str =
    "access route: draft the ask in C1 (no open thread: draft the ask in the owning channel)\n";

#[test]
fn both_judge_paths_and_the_route_take_ids_exactly_as_given() {
    let home = home_of("draft-exact-ids");
    let draft = write(
        &home,
        "draft.txt",
        "<@U1> I need access to approve the rename by Friday?\n",
    );
    let directory = write(
        &home,
        "dir.json",
        r#"{"channels":[{"id":"C1","owns":["rename"],"members":["U1"]}],"threads":[]}"#,
    );
    let judge = [
        "draft",
        "judge",
        "--draft",
        &draft,
        "--channel",
        "C1\t",
        "--directory",
        &directory,
    ];
    for args in [judge.to_vec(), [&judge[..], &["--scores", PASS]].concat()] {
        let (code, said) = run(&home, false, &args);
        assert_eq!(code, 1, "{args:?}: {said}");
        assert!(
            said.contains("channel C1\t is not in the directory"),
            "{said}"
        );
        assert!(!said.contains("PASS for"), "{said}");
    }
    let route = ["draft", "route", "--ask", &draft, "--directory", &directory];
    for (teammate, end) in [
        ("U1", "; teammate: in thread\n"),
        ("U1\t", "; teammate: link from the original thread\n"),
    ] {
        let said = ok(&home, &[&route[..], &["--teammate", teammate]].concat());
        assert!(said.ends_with(end), "{teammate:?}: {said}");
    }
}

#[test]
fn drafts_take_any_text() {
    let home = home_of("draft-any-language");
    let mut wrong = Vec::new();
    for (label, text) in TEXTS {
        let gap = space(label);
        let draft = write(
            &home,
            "draft.txt",
            &format!("<@U1> I need access to approve the {text} rename by Friday?{gap}\n"),
        );
        let topic = serde_json::to_string(text).unwrap();
        let directory = write(
            &home,
            "dir.json",
            &format!(
                "{{\"channels\":{gap}[{{\"id\":{gap}\"C1\",{gap}\"members\":{gap}[\"U1\"],{gap}\"owns\":{gap}[\"rename\"],{gap}\"topic\":{gap}{topic}}}],{gap}\"threads\":{gap}[]}}{gap}\n"
            ),
        );
        let judge = [
            "draft",
            "judge",
            "--draft",
            &draft,
            "--channel",
            "C1",
            "--directory",
            &directory,
        ];
        let (code, said) = run(&home, false, &[&judge[..], &["--scores", PASS]].concat());
        if code != 0 || !said.contains("PASS for C1") {
            wrong.push(format!("{label}: judge --scores: {code} {said}"));
        }
        let (code, said) = run(&home, false, &judge);
        if code != 0 || !said.contains("draft judge: passes for C1") {
            wrong.push(format!("{label}: judge: {code} {said}"));
        }
        let route = ["draft", "route", "--ask", &draft, "--directory", &directory];
        let (code, said) = run(&home, false, &route);
        if code != 0 || said != ROUTE {
            wrong.push(format!("{label}: route: {code} {said}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_plugin_takes_a_company_name_in_any_language() {
    // The company, then the folder name from the letters that are possible.
    let names = [
        ("Acme “Labs”", "acme-labs"),
        ("Acme — Labs", "acme-labs"),
        ("Acme 🎉", "acme"),
        ("José", "jos"),
        ("Nestlé", "nestl"),
        // The folder name uses the Unicode lowercase, as before.
        ("İstanbul", "i-stanbul"),
        ("Acme Привет", "acme"),
        ("Acme\tLabs", "acme-labs"),
        ("Acme\r\nLabs", "acme-labs"),
    ];
    let mut wrong = Vec::new();
    for (company, folder) in names {
        let home = home_of("plugin-any-language");
        ok(&home, &["init"]);
        let (code, said) = run(&home, false, &["plugin", "new", company, "--no-prompt"]);
        let made = home
            .home
            .join(format!("careerbrew-plugins/careerbrew-{folder}"));
        let terms = std::fs::read_to_string(made.join("sensitive-terms.txt")).unwrap_or_default();
        // The name is one line in the terms file, so no part of it is lost.
        let line = company.replace("\r\n", " ").replace('\t', " ");
        if code != 0 || !terms.lines().any(|saved| saved == line) {
            wrong.push(format!("{company:?}: {code} {said} terms: {terms:?}"));
        }
        let manifest =
            std::fs::read_to_string(made.join("careerbrew-plugin.yaml")).unwrap_or_default();
        if !manifest.lines().any(|row| row == format!("name: {folder}")) {
            wrong.push(format!("{company:?}: manifest: {manifest:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));

    // A name with no possible letter gets the message that exists.
    let home = home_of("plugin-no-letter");
    let (code, said) = run(&home, false, &["plugin", "new", "Привет", "--no-prompt"]);
    assert_eq!(code, 2, "{said}");
    assert!(
        said.contains("cannot make a plugin name from 'Привет'"),
        "{said}"
    );
}

#[test]
fn a_project_name_in_any_language_is_an_unknown_project() {
    let home = home_of("project-any-language");
    ok(&home, &["work", "project", "add", "alpha"]);
    ok(
        &home,
        &[
            "work",
            "task",
            "Synthetic task",
            "--hours",
            "1",
            "--why",
            "synthetic",
        ],
    );
    let file = write(&home, "notes.md", "");
    let folder = home.home.join("notes");
    std::fs::create_dir_all(&folder).unwrap();
    let folder = folder.to_str().unwrap().to_owned();
    let saved = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
    let mut wrong = Vec::new();
    for (label, name) in TEXTS {
        let commands: [&[&str]; 9] = [
            &["work", "project", "update", name, "team", "synthetic note"],
            &["work", "project", "next", name, "t001"],
            &["work", "project", "memory", name, &file],
            &["work", "project", "memory", name, &folder],
            &["work", "project", "gate", name, "tool"],
            &[
                "work", "project", "quiz", name, "--asked", "3", "--missed", "1",
            ],
            &["work", "project", "archive", name],
            &["work", "project", "explain", name],
            &["work", "session", "open", name],
        ];
        for args in commands {
            let (code, said) = run(&home, false, args);
            if matches!(code, 0 | 64) || !said.contains("unknown project") {
                wrong.push(format!("{label}: {args:?}: {code} {said}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    let after = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
    assert_eq!(after, saved);
}

/// True when some object in `json` holds each field of `want`.
fn has_row(json: &serde_json::Value, want: &serde_json::Value) -> bool {
    use serde_json::Value;
    match json {
        Value::Object(map) => {
            want.as_object()
                .unwrap()
                .iter()
                .all(|(key, value)| map.get(key) == Some(value))
                || map.values().any(|inner| has_row(inner, want))
        }
        Value::Array(rows) => rows.iter().any(|inner| has_row(inner, want)),
        _ => false,
    }
}

#[test]
fn signals_take_a_source_name_in_any_language() {
    let mut wrong = Vec::new();
    for (label, text) in TEXTS {
        let home = home_of("signals-any-language");
        let source = format!("plugin:{text}");
        let item = serde_json::json!({
            "id": "p1",
            "kind": "plugin",
            "status": "dismissed",
            "decided_at": "2026-11-18T10:00:00+00:00",
            "origin": source,
        });
        std::fs::create_dir_all(home.data.join("day")).unwrap();
        std::fs::write(
            home.data.join("day/inbox.json"),
            serde_json::json!({ "items": [item] }).to_string(),
        )
        .unwrap();
        // A terminal shows the source name; a pipe hides it.
        for (terminal, shown) in [(true, source.as_str()), (false, "(hidden)")] {
            let (code, said) = run(&home, terminal, &["signals"]);
            let row = format!("from {shown}: 0 accepted, 1 dismissed");
            if code != 0 || !said.contains(&row) || (!terminal && said.contains(&source)) {
                wrong.push(format!("{label}: signals {terminal}: {code} {said:?}"));
            }
            let mut command = native_command(&home, &["signals", "--json"]);
            if terminal {
                command.env("CAREERBREW_NATIVE_STDOUT_TTY", "1");
            }
            let done = command.output().unwrap();
            let out = String::from_utf8_lossy(&done.stdout);
            let json: serde_json::Value = serde_json::from_str(&out).unwrap_or_default();
            let want = serde_json::json!({
                "signal": "inbox",
                "kind": "plugin",
                "source": shown,
                "accepted": 0,
                "dismissed": 1,
                "muted": false,
            });
            if !done.status.success() || !has_row(&json, &want) {
                wrong.push(format!("{label}: signals --json {terminal}: {out}"));
            }
        }
        let (code, said) = run(&home, true, &["signals", "reset", "plugin", &source]);
        if code != 0 || !said.contains("1 decision(s) forgotten") {
            wrong.push(format!("{label}: reset: {code} {said}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
