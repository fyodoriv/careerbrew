mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::*;
use oracle::{assert_same, compare_live, prepare_setup};
use std::fs;
use std::path::Path;

const CLAIM: &str = r#"{"claim":"Built a test suite!", "project":"Sample","date":"2026-11-19","status":"merged","role":"led","verdict":"pass","round":2}"#;
const LINK: &str = r#"{"claim":"Published a demo","url":"https://EXAMPLE.com/demo/#demo","fetched_at":"2026-11-20T08:45:01Z"}"#;

#[test]
fn route302_new_proofs() {
    strict("2026-11-20T09:00:00+00:00");
    for files in [
        &[
            (".plaintext", ""),
            (
                "work/proofs/records.jsonl",
                "{\"id\":\"p0000000000\",\"claim\":\"Older\",\"sources\":[]}\n",
            ),
        ][..],
        &[],
        &[
            (".plaintext", ""),
            ("profile.yaml", "sensitive: [added, imported, saved]\n"),
        ],
    ] {
        let h = prepare_setup(&Setup {
            id: "intake",
            cli: &[],
            files,
        });
        let dir = h._dir.path().join("cache");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("b.jsonl"), format!("\n{LINK}\n")).unwrap();
        fs::write(dir.join("a.jsonl"), format!("{CLAIM}\n")).unwrap();
        let file = h._dir.path().join("save.json");
        fs::write(&file, format!(r#"{{"proofs":[{CLAIM},{LINK}]}}"#)).unwrap();
        let mut save = vec!["work", "proofs", "save", "--file", file.to_str().unwrap()];
        let mut import = vec!["work", "proofs", "import", dir.to_str().unwrap()];
        for args in [&mut save, &mut import] {
            let (summary, _) = compare_live(&h, args, true, "proof summary");
            if files.iter().any(|(file, _)| *file == "profile.yaml") {
                assert!(summary
                    .stdout
                    .starts_with("proofs [REDACTED]: 2 [REDACTED],"));
            }
            args.push("--json");
            assert_same(
                &h,
                args,
                true,
                if args[2] == "save" {
                    "work.proofs.save"
                } else {
                    "work.proofs.import"
                },
            );
        }
        // A mapping with no list of proofs gets Python's error (#1995).
        fs::write(&file, "{\"channels\": []}\n").unwrap();
        assert_same(&h, &save, true, "no proof list");
        // The second item is unchanged. Count it without duplicating the first.
        fs::write(&file, format!("[{CLAIM},{CLAIM}]")).unwrap();
        assert_same(&h, &save, true, "merge");
        fs::write(
            dir.join("c.jsonl"),
            r#"{"claim":"Read the file","file":"copy.txt"}"#,
        )
        .unwrap();
        assert_same(&h, &import, false, "snapshot");
    }
}

/// A bad proof is named by its place and field, before anything is written.
#[test]
fn proof_refusals_name_the_field() {
    strict("2026-11-20T09:00:00+00:00");
    let h = prepare_setup(&Setup {
        id: "intake-refusals",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let file = h._dir.path().join("save.json");
    let args = ["work", "proofs", "save", "--file", file.to_str().unwrap()];
    let long = format!(r#"{{"claim":"{}"}}"#, "x".repeat(2001));
    for bad in [
        "5",
        r#"{"claim":""}"#,
        long.as_str(),
        r#"{"claim":"c","status":"done"}"#,
        r#"{"claim":"c","role":"owner"}"#,
        r#"{"claim":"c","date":"2026-13-01"}"#,
        r#"{"claim":"c","window":"2026-11-05..2026-11-01"}"#,
        r#"{"claim":"c","window":["2026-11-05"]}"#,
        r#"{"claim":"c","metric":"CPU fell 5%"}"#,
        r#"{"claim":"c","sources":"x"}"#,
        r#"{"claim":"c","sources":[5]}"#,
        r#"{"claim":"c","sources":[{"url":"https://example.com/a"}]}"#,
        r#"{"claim":"c","sources":[{"url":"not a url","fetched_at":"2026-12-10"}]}"#,
        r#"{"claim":"c","url":"https://example.com/a","fetched_at":"soon"}"#,
        r#"{"claim":"c","url":"https://example.com/a","fetched_at":1e20}"#,
        r#"{"claim":"c","verdict":"pass","status":"merged"}"#,
        r#"{"claim":"c","round":-1}"#,
        r#"{"claim":"c","verdict":"maybe"}"#,
        r#"{"claim":"c","project":5}"#,
        r#"{"claim":"c","co_owners":5}"#,
        r#"{"claim":"c","sources":["not a url"]}"#,
        r#"{"claim":"c","sources":[""]}"#,
        r#"{"claim":"c","sources":["https://example.com/a"]}"#,
    ] {
        fs::write(&file, format!("[{CLAIM},{bad}]")).unwrap();
        assert_same(&h, &args, true, &format!("proof refusal of {bad:.120}"));
    }
}

/// The import counts what it skips, keeps a raw row as unjudged, and takes the
/// index's own time for a source that has none.
#[test]
fn proof_import_counts_what_it_skips() {
    strict("2026-11-20T09:00:00+00:00");
    let h = prepare_setup(&Setup {
        id: "intake-skips",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let dir = h._dir.path().join("cache");
    fs::create_dir(&dir).unwrap();
    fs::write(h._dir.path().join("outside.txt"), "outside the folder").unwrap();
    for (name, text) in [
        (
            "index.json",
            r#"{"claims":{"Led the rewrite":{"status":"merged","role":"led","date":"2026-11-03","verdict":"pass","round":2,"files":["pr-12.json",{"file":"thread.txt","url":"https://chat.example.com/t/1"}]},"a raw row":["pr-12.json","../outside.txt","missing.txt"],"plain file":{"url":"https://example.com/p","files":["thread.txt"]},"a number":7,"sparse file fields":{"date":"2026-11-03","sources":[{"url":"https://example.com/n","file":null},{"url":"https://example.com/e","file":""},{"url":"https://example.com/l","file":[],"path":0},{"url":"https://example.com/p2","file":null,"path":"thread.txt"}]}}}"#,
        ),
        (
            "pr-12.json",
            r#"{"url":"https://example.com/pull/12","fetched_at":"2026-11-19T08:00:00Z","content":"pull 12 merged"}"#,
        ),
        ("thread.txt", "a raw chat thread"),
        (
            "judged.jsonl",
            "{\"claim\":\"another raw row\",\"url\":\"https://example.com/pull/31\",\"status\":\"open\"}\nnot json\n{\"status\":\"open\"}\n\n{\"claim\":\"bad role\",\"role\":\"owner\"}\n",
        ),
    ] {
        fs::write(dir.join(name), text).unwrap();
        fs::File::options()
            .write(true)
            .open(dir.join(name))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_790_000_000))
            .unwrap();
    }
    for verdict in [&[][..], &["--verdict", "pass", "--round", "1"]] {
        let mut args = vec!["work", "proofs", "import", dir.to_str().unwrap()];
        args.extend(verdict);
        compare_live(&h, &args, true, "import summary");
        args.push("--json");
        assert_same(&h, &args, true, "work.proofs.import");
    }
}

/// Claims are saved in the order of the index, and a file or a line that
/// Python cannot read is skipped or refused as Python does it.
#[test]
fn proof_files_are_read_as_python_reads_them() {
    strict("2026-11-20T09:00:00+00:00");
    let h = prepare_setup(&Setup {
        id: "intake-unreadable",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    const ROW: &str =
        "{\"claim\":\"kept\",\"url\":\"https://example.com/a\",\"fetched_at\":\"2026-11-10\"}\n";
    const FULL: &str = r#"{"claim":"kept","status":"merged","role":"led","date":"2026-11-03","sources":[{"url":"https://example.com/a","fetched_at":"2026-11-10"}]}"#;
    let write = |name: &str, bytes: &[u8]| {
        let path = h._dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_790_000_000))
            .unwrap();
        path.to_str().unwrap().to_owned()
    };
    for (folder, index, text) in [
        (
            "order",
            "index.json",
            &br#"{"zeta":{"url":"https://example.com/1"},"Alpha":{"url":"https://example.com/2"},"mid":{"url":"https://example.com/3"},"zeta":{"url":"https://example.com/4"}}"#[..],
        ),
        (
            "number",
            "index.yaml",
            b"2: {url: \"https://example.com/5\"}\nnine: {url: \"https://example.com/6\"}\n",
        ),
        (
            "date",
            "index.yaml",
            b"- claim: x\n  date: 2026-02-30\n",
        ),
        ("broken", "index.json", b"{not: [valid"),
        ("bytes", "index.json", b"\xff\xfe"),
        // A date is no claim as a key, and no file list as a value.
        (
            "datekey",
            "index.yaml",
            b"2026-11-03: {url: \"https://example.com/7\"}\n",
        ),
        (
            "datevalue",
            "index.yaml",
            b"x: 2026-11-03\ny: {url: \"https://example.com/8\"}\n",
        ),
    ] {
        write(&format!("{folder}/{index}"), text);
        let rows = format!(
            "{}{{\"claim\":\"late\",\"url\":\"https://example.com/b\",\"fetched_at\":NaN}}\n{{\"claim\":\n",
            ROW.replace("kept", folder).replace("/a", folder)
        );
        let path = write(&format!("{folder}/rows.jsonl"), rows.as_bytes());
        let dir = Path::new(&path).parent().unwrap().to_str().unwrap();
        assert_same(&h, &["work", "proofs", "import", dir], true, folder);
    }
    let surrogate = FULL
        .replace("kept", "other")
        .replace(r#""2026-11-10""#, r#""2026-11-10","snapshot":"\ud800""#);
    for (name, bytes) in [
        ("syntax.json", b"{not: [valid".to_vec()),
        ("date.yaml", b"- claim: x\n  date: 2026-02-30\n".to_vec()),
        ("bytes.json", b"[{\"claim\":\"\xff\"}]".to_vec()),
        (
            "dateclaim.yaml",
            b"- claim: 2026-11-01\n  date: 2026-11-03\n".to_vec(),
        ),
        (
            "surrogate.json",
            format!("[{FULL},{surrogate}]").into_bytes(),
        ),
    ] {
        let file = write(name, &bytes);
        let args = [
            "work",
            "proofs",
            "save",
            "--file",
            &file,
            "--verdict",
            "pass",
        ];
        assert_same(&h, &args, true, name);
    }
    // Python reads these, so native must not refuse, skip or change them.
    const FLOW: &str = "- claim: x\n  co_owners: [a,\n]\n";
    let save = |name: &str, bytes: &[u8]| {
        let file = write(name, bytes);
        let args = [
            "work",
            "proofs",
            "save",
            "--file",
            &file,
            "--verdict",
            "pass",
        ];
        assert_same(&h, &args, true, name);
    };
    save("flow.yaml", FLOW.as_bytes());
    const WHOLE: &str = "- claim: x\n  status: merged\n  role: led\n";
    let timed = format!("{WHOLE}  date: 2026-11-03 10:00:00\n");
    save("timed.yaml", timed.as_bytes());
    let measured = format!("{WHOLE}  date: 2026-11-03\n  metric: 2026-11-01\n  metric_scope: x\n");
    save("metric.yaml", measured.as_bytes());
    // Keep an explicit port in the source URL.
    let local = FULL.replace("https://example.com/a", "http://localhost:8080/a");
    save("local.json", format!("[{local}]").as_bytes());
    let noted = FULL.replace(r#""role":"led""#, r#""role":"led","note":"\ud800""#);
    save("note.json", format!("[{noted}]").as_bytes());
    let unused = FULL.replace(
        r#""2026-11-10""#,
        r#""2026-11-10","snapshot":"ok","body":"\ud800""#,
    );
    save("unused.json", format!("[{unused}]").as_bytes());
    let huge = "{\"claim\":\"big\",\"url\":\"https://example.com/c\",\"fetched_at\":\"2026-11-10\",\"n\":1e400}\n";
    for (folder, name, text) in [
        ("flow", "index.yaml", FLOW.to_owned()),
        ("huge", "rows.jsonl", format!("{huge}{ROW}")),
    ] {
        let path = write(&format!("{folder}/{name}"), text.as_bytes());
        let dir = Path::new(&path).parent().unwrap().to_str().unwrap();
        assert_same(&h, &["work", "proofs", "import", dir], true, folder);
    }
}

/// Buffered and direct pipes must use the same project validation.
#[test]
fn piped_proof_lists_validate_project_dates_natively() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    strict("2026-11-20T09:00:00+00:00");
    let h = prepare_setup(&Setup {
        id: "intake-stdin",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let args = ["work", "proofs", "save", "--file", "-"];
    let piped = |mut command: Command, text: &str| {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let native = |kept: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
        command.args(args);
        base(&mut command, &h);
        if kept {
            command.env("CAREERBREW_NATIVE_STDIN_BUFFERED", "1");
        }
        command
    };
    // The CLI logs failed commands. No proof data may change.
    let tree = || {
        let mut files = Vec::new();
        walk(&h.data, &h.data, &mut files);
        files.sort();
        files
    };
    let before = tree();
    let dated_project = "- claim: kept\n  project: 2026-11-03\n";
    for kept in [true, false] {
        let result = piped(native(kept), dated_project);
        assert_eq!(result.status.code(), Some(2));
        assert_eq!(
            result.stdout,
            b"error: proof 1: project is text (breaks US-129)\n"
        );
        assert!(result.stderr.is_empty());
        assert_eq!(tree(), before);
    }
    let native = |kept| {
        let mut command = native(kept);
        command.args(["--verdict", "pass"]);
        command
    };
    let result = piped(native(true), dated_project);
    assert_eq!(result.status.code(), Some(2));
    assert_eq!(result.stdout, b"error: proof 1: a proof with verdict pass needs a status, a role and a date or window (breaks US-129)\n");
    assert_eq!(tree(), before);
    let quoted = "- claim: quoted\n  project: '2026-11-03'\n  date: 2026-11-03\n  status: merged\n  role: led\n";
    assert_eq!(piped(native(true), quoted).status.code(), Some(0));
    let saved = fs::read_to_string(h.data.join("work/proofs/records.jsonl")).unwrap();
    let row: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(row["project"], "2026-11-03");

    // An unused note cannot change a saved proof.
    let noted =
        r#"[{"claim":"kept","status":"merged","role":"led","date":"2026-11-03","note":"\ud800"}]"#;
    assert_eq!(piped(native(true), noted).status.code(), Some(0));
    assert_eq!(piped(native(false), noted).status.code(), Some(0));
    // A port is part of the source URL.
    let local = r#"[{"claim":"x","status":"merged","role":"led","date":"2026-11-03","url":"http://localhost:8080/a","fetched_at":"2026-11-03"}]"#;
    assert_eq!(piped(native(true), local).status.code(), Some(0));
    assert!(h.data.join("work/proofs/records.jsonl").exists());
    let dated = "- claim: 2026-11-01\n  date: 2026-11-03\n";
    let refused = piped(native(true), dated);
    assert_eq!(refused.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&refused.stdout).contains("a proof needs a claim"));
}

/// `NaN` is no JSON number to Python's YAML reader, so it is a bad fetch time.
#[test]
fn a_proofs_file_with_nan_is_refused() {
    strict("2026-11-20T09:00:00+00:00");
    let h = prepare_setup(&Setup {
        id: "intake-nan",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let file = h._dir.path().join("save.json");
    let args = ["work", "proofs", "save", "--file", file.to_str().unwrap()];
    for number in ["NaN", "Infinity", "-Infinity"] {
        let bad = format!(
            r#"{{"claim":"c","url":"https://example.com/a","fetched_at":{number},"snapshot":"s"}}"#
        );
        fs::write(&file, format!("[{CLAIM},{bad}]")).unwrap();
        assert_same(&h, &args, true, number);
    }
    assert!(!h.data.join("work/proofs").exists(), "no file changed");
}

/// A refused correction, retirement or month says why and saves nothing.
#[test]
fn proof_corrections_are_refused_by_name() {
    strict("2026-11-20T09:00:00+00:00");
    let h = prepare_setup(&Setup {
        id: "intake-corrections",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "work/proofs/records.jsonl",
                "{\"id\":\"p1\",\"claim\":\"c\",\"project\":\"x\",\"status\":\"merged\",\"role\":\"led\",\"start\":\"2026-11-03\",\"end\":\"2026-11-03\",\"metric\":\"\",\"metric_scope\":\"\",\"co_owners\":[],\"sources\":[],\"verdict\":\"pass\",\"round\":1,\"history\":[]}\n",
            ),
        ],
    });
    for (field, value, reason) in [
        ("role", "led", " "),
        ("role", "owner", "r"),
        ("role", "", "r"),
        ("status", "done", "r"),
        ("status", "", "r"),
        ("claim", "", "r"),
        ("metric", "4", "r"),
        ("when", "soon", "r"),
        ("when", "", "r"),
        ("when", "2026-11-05..2026-11-01", "r"),
    ] {
        let args = [
            "work", "proofs", "correct", "p1", "--field", field, "--value", value, "--reason",
            reason,
        ];
        assert_same(&h, &args, true, "correction refusal");
    }
    // Python reads any run of spaces as one dash, so this is no refusal.
    let args = [
        "work",
        "proofs",
        "correct",
        "p1",
        "--field",
        "status",
        "--value",
        "in\treview",
        "--reason",
        "r",
    ];
    assert_same(&h, &args, false, "correction with a tab");
    for args in [
        &["work", "proofs", "list", "--month", "2026-+5"][..],
        &["work", "proofs", "retire", "p1", "--reason", " "],
        &["work", "proofs", "retire", "p0000000000", "--reason", "r"],
        &["work", "proofs", "list", "--month", "2026-13"],
        &["work", "proofs", "view", "monthly", "--month", "soon"],
    ] {
        assert_same(&h, args, true, "proof refusal");
    }
}
