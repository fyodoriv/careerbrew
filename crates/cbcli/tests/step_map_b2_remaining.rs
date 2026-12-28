//! Native cases that need a real Git index or HTTP request capture.
mod common;

use careerbrew_voice::http::{Fixture, Reply};
use serde_json::{json, Value};
use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use std::process::{Command, Stdio};

const TERM: &str = "SyntheticIndexCanary";
const NON_TERM: &str = "SyntheticUnlistedDiagnostic";

fn checkout() -> (common::Home, std::path::PathBuf) {
    let home = common::prepare_setup(&common::Setup {
        id: "map-b2-staged-privacy",
        cli: &[],
        files: &[(".plaintext", ""), ("sensitive-terms.txt", TERM)],
    });
    let repo = home.home.join("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "--template="]);
    fs::write(repo.join("document.txt"), "clean\n").unwrap();
    git(&repo, &["add", "--", "document.txt"]);
    git(&repo, &["commit", "-qm", "synthetic base"]);
    (home, repo)
}

fn git_cmd(repo: &Path) -> Command {
    let mut cmd = Command::new("/usr/bin/git");
    cmd.env_clear().args([
        "-c",
        "user.email=test@example.com",
        "-c",
        "user.name=Test",
        "-c",
        "commit.gpgsign=false",
    ]);
    cmd.current_dir(repo);
    cmd
}

fn git(repo: &Path, args: &[&str]) -> String {
    let out = git_cmd(repo).args(args).output().unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn utf16le(text: &str) -> Vec<u8> {
    [0xff, 0xfe]
        .into_iter()
        .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
        .collect()
}

fn scan(home: &common::Home, repo: &Path, staged: bool) -> Command {
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, home);
    cmd.args(["privacy", "scan", "--repo"]).arg(repo);
    if staged {
        cmd.arg("--staged");
    }
    cmd
}

fn result(mut cmd: Command, code: i32) -> String {
    let output = cmd.output().unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    for stream in [
        text.as_str(),
        String::from_utf8_lossy(&output.stderr).as_ref(),
    ] {
        assert!(!stream.contains(TERM));
        assert!(!stream.replace('\0', "").contains(NON_TERM));
    }
    text
}

fn cli(home: &common::Home, args: &[&str], code: i32) -> String {
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, home);
    cmd.args(args);
    result(cmd, code)
}

#[test]
fn a_clean_or_missing_worktree_cannot_hide_a_staged_term() {
    let (home, repo) = checkout();
    let doc = repo.join("document.txt");
    fs::write(&doc, "new clean\n").unwrap();
    git(&repo, &["add", "--", "document.txt"]);
    fs::write(&doc, TERM).unwrap();
    assert!(result(scan(&home, &repo, true), 0).contains("0 finding(s)"));
    let working = result(scan(&home, &repo, false), 1);
    assert!(working
        .lines()
        .any(|row| row.contains("document.txt:1:") && row.contains("working:")));
    git(&repo, &["add", "--", "document.txt"]);
    fs::write(&doc, "clean\n").unwrap();
    for missing in [false, true] {
        if missing {
            fs::remove_file(&doc).unwrap();
        }
        for staged in [true, false] {
            let text = result(scan(&home, &repo, staged), 1);
            assert!(text
                .lines()
                .any(|row| row.contains("document.txt:1:") && row.contains("staged:")));
        }
    }
}

#[test]
fn an_alternate_index_keeps_odd_paths_symlinks_and_private_paths() {
    let (home, repo) = checkout();
    let index = home.home.join("alternate-index");
    let git = |args: &[&OsStr]| {
        let out = git_cmd(&repo)
            .env("GIT_INDEX_FILE", &index)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    };
    git(&[OsStr::new("read-tree"), OsStr::new("HEAD")]);
    let mut names = vec![OsStr::new("-odd\nname.txt")];
    let invalid = OsStr::from_bytes(b"odd-\xff\nname.txt");
    match fs::write(repo.join(invalid), TERM) {
        Ok(()) => names.push(invalid),
        Err(err) if err.raw_os_error() == Some(libc::EILSEQ) => (),
        Err(err) => panic!("{err}"),
    }
    fs::write(repo.join(names[0]), TERM).unwrap();
    let private_dir = Path::new("private");
    let record = private_dir.join("record.txt");
    fs::create_dir(repo.join(private_dir)).unwrap();
    fs::write(repo.join(&record), "clean\n").unwrap();
    symlink(TERM, repo.join("linked-draft")).unwrap();
    let mut args = vec![OsStr::new("add"), OsStr::new("--")];
    args.extend(names.iter().copied());
    args.extend([OsStr::new("linked-draft"), record.as_os_str()]);
    git(&args);
    for name in &names {
        fs::remove_file(repo.join(name)).unwrap();
    }
    fs::remove_file(repo.join("linked-draft")).unwrap();
    let mut cmd = scan(&home, &repo, true);
    cmd.env("GIT_INDEX_FILE", &index);
    let text = result(cmd, 1);
    assert!(
        text.contains("linked-draft:1:") && text.contains("private/record.txt: path-under-private")
    );
    for name in &names {
        assert!(text.contains(name.to_string_lossy().as_ref()), "{text:?}");
    }
    assert!(text.contains(&format!("{} finding(s)", names.len() + 2)));
}

#[test]
fn gitlinks_even_when_ignored_non_utf8_blobs_and_unmerged_entries_fail_closed() {
    let (home, repo) = checkout();
    let head = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["config", "diff.ignoreSubmodules", "all"]);
    git(
        &repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{},submodule", head.trim()),
        ],
    );
    for staged in [true, false] {
        assert!(result(scan(&home, &repo, staged), 1).contains("scan-incomplete"));
    }
    git(
        &repo,
        &["update-index", "--force-remove", "--", "submodule"],
    );
    fs::write(
        repo.join("document.txt"),
        utf16le(&format!("{TERM}\n{NON_TERM}\n")),
    )
    .unwrap();
    git(&repo, &["add", "--", "document.txt"]);
    for staged in [true, false] {
        assert!(result(scan(&home, &repo, staged), 1).contains("scan-incomplete"));
    }
    let oid = git(&repo, &["rev-parse", "HEAD:document.txt"]);
    let (oid, zeros) = (oid.trim(), "0".repeat(oid.trim().len()));
    let mut child = git_cmd(&repo)
        .args(["update-index", "--index-info"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.take().unwrap(),
        "0 {zeros}\tdocument.txt\n100644 {oid} 1\tdocument.txt\n100644 {oid} 2\tdocument.txt"
    )
    .unwrap();
    assert!(child.wait().unwrap().success());
    assert!(result(scan(&home, &repo, true), 1).contains("scan-incomplete"));
}

/// A staged path with a byte that is no UTF-8 and a line break is one entry.
#[test]
fn a_non_utf8_path_with_a_line_break_is_read_as_one_entry() {
    let (home, repo) = checkout();
    let blob = home.home.join("blob");
    fs::write(&blob, TERM).unwrap();
    let oid = git(&repo, &["hash-object", "-w", blob.to_str().unwrap()]);
    let added = git_cmd(&repo)
        .args(["update-index", "--add", "--cacheinfo", "100644", oid.trim()])
        .arg(OsStr::from_bytes(b"odd-\xff\nname.txt"))
        .output()
        .unwrap();
    assert!(added.status.success(), "{added:?}");
    let text = result(scan(&home, &repo, true), 1);
    assert!(text.contains("1 finding(s)"), "{text}");
    // The one finding is the term in the whole path, not a failed scan.
    assert!(text.contains("odd-\u{fffd}\nname.txt"), "{text}");
    // These distinct index names render alike. Neither finding may hide the other.
    let second = git_cmd(&repo)
        .args(["update-index", "--add", "--cacheinfo", "100644", oid.trim()])
        .arg(OsStr::from_bytes(b"odd-\xfe\nname.txt"))
        .output()
        .unwrap();
    assert!(second.status.success());
    let report = careerbrew_setup::leak_check::scan_repo(&repo, true, &[TERM.to_owned()]);
    let mut paths: Vec<_> = report
        .findings
        .iter()
        .map(|(path, _)| path.as_bytes())
        .collect();
    paths.sort_unstable();
    assert_eq!(
        paths,
        [
            b"odd-\xfe\nname.txt".as_slice(),
            b"odd-\xff\nname.txt".as_slice()
        ]
    );
    let mut report = report;
    report
        .findings
        .push((report.findings[0].0.clone(), "another-term".into()));
    let rows = careerbrew_setup::machine::readiness_rows(&serde_json::json!({
        "scan_ok": false,
        "scan_files": report.readiness_files(),
    }));
    let name = "odd-\u{fffd}\nname.txt";
    let expected = format!("move company content out of: {name}, {name}; it belongs in the plugin");
    assert!(rows.iter().any(|row| row["fix"] == expected), "{rows:?}");
    assert!(!text.contains("scan-incomplete"), "{text}");
}

#[test]
fn git_read_errors_and_index_rewrites_fail_closed() {
    let (home, repo) = checkout();
    fs::write(repo.join("document.txt"), "new clean\n").unwrap();
    git(&repo, &["add", "--", "document.txt"]);
    fs::write(repo.join("other.txt"), "also clean\n").unwrap();
    let wrapper = home.home.join("git");
    fs::write(
        &wrapper,
        r#"#!/bin/sh
set -eu
case "${FAIL_MODE}:${3-}" in
  diff:diff|blob:cat-file)
    printf '%s\n' "$NON_TERM" >&2
    exit 1;;
  change:cat-file|restore:cat-file)
    if [ ! -e "$HOME/changed" ]; then
      /usr/bin/git -C "$2" add -- other.txt
      if [ "$FAIL_MODE" = restore ]; then
        /usr/bin/git -C "$2" update-index --force-remove -- other.txt
      fi
      : > "$HOME/changed"
    fi;;
esac
exec /usr/bin/git "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
    for mode in ["diff", "blob", "change", "restore"] {
        let _ = fs::remove_file(home.home.join("changed"));
        git(
            &repo,
            &["update-index", "--force-remove", "--", "other.txt"],
        );
        let mut cmd = scan(&home, &repo, true);
        cmd.env("PATH", format!("{}:{}", home.home.display(), home.path))
            .env("FAIL_MODE", mode)
            .env("NON_TERM", NON_TERM);
        let text = result(cmd, 1);
        assert!(text.contains("scan-incomplete"), "{mode}: {text}");
        assert_eq!(
            home.home.join("changed").exists(),
            matches!(mode, "change" | "restore")
        );
    }
}

#[test]
fn staged_pngs_need_the_snapshot_path_bounded_shape_and_clean_pixels() {
    let (home, repo) = checkout();
    let variants: Value =
        serde_json::from_str(include_str!("fixtures/map-b2-index-png.json")).unwrap();
    let png = |name: &str| {
        let hex = variants[name].as_str().unwrap();
        (0..hex.len())
            .step_by(2)
            .map(|n| u8::from_str_radix(&hex[n..n + 2], 16).unwrap())
            .collect::<Vec<_>>()
    };
    let rel = "web/visual/__screenshots__/fixture/sample.png";
    fs::create_dir_all(repo.join(rel).parent().unwrap()).unwrap();
    let staged = |data: &[u8], path: &str, code| {
        fs::write(repo.join(path), data).unwrap();
        git(&repo, &["add", "--", path]);
        result(scan(&home, &repo, true), code)
    };
    let clean = png("clean");
    let real = "web/visual/__screenshots__/fixture/real.png";
    fs::write(repo.join(real), include_bytes!(
        "../../../web/visual/__screenshots__/us-07-evidence.spec.ts/recent-evidence-desktop-linux.png"
    )).unwrap();
    git(&repo, &["add", "--", real]);
    let admitted = staged(&clean, rel, 0);
    let notes: Vec<_> = admitted
        .lines()
        .filter(|line| line.starts_with("NOTE "))
        .collect();
    assert_eq!(notes.len(), 2, "{admitted}");
    for path in [rel, real] {
        assert!(
            notes.iter().any(
                |line| line.contains(path) && line.contains("image pixels are not OCR-scanned")
            ),
            "{admitted}"
        );
    }
    assert!(staged(&clean, "arbitrary.png", 1).contains("scan-incomplete"));
    git(
        &repo,
        &["update-index", "--force-remove", "--", "arbitrary.png"],
    );
    for name in ["text", "ztext", "extra", "large", "short", "filter"] {
        assert!(
            staged(&png(name), rel, 1).contains("scan-incomplete"),
            "{name}"
        );
    }
    let mut bad_crc = clean.clone();
    bad_crc[29] ^= 1;
    let trailing = [clean.as_slice(), b"trailing"].concat();
    let utf16 = utf16le(&format!("{TERM}\n{NON_TERM}\n"));
    for data in [
        b"not an image",
        TERM.as_bytes(),
        &utf16,
        b"\x89PNG\r\n\x1a\nnot a PNG",
        &clean[..9],
        &clean[..clean.len() - 1],
        &bad_crc,
        &trailing,
    ] {
        assert!(staged(data, rel, 1).contains("scan-incomplete"));
    }
    for (encoding, how) in [
        ("utf8", ""),
        ("utf16le", " UTF-16 literal"),
        ("utf16be", " UTF-16 literal"),
    ] {
        for level in [0, 9] {
            let text = staged(&png(&format!("{encoding}-{level}")), rel, 1);
            assert!(
                text.contains(&format!("staged snapshot pixels:{how}")),
                "{text}"
            );
            if level == 0 {
                assert!(
                    text.contains(&format!("staged snapshot bytes:{how}")),
                    "{text}"
                );
            }
        }
    }
}

fn reply(value: Value) -> Reply {
    Reply::Json(200, value.to_string().into_bytes())
}

fn graph_message(id: &str, sender: &str, subject: &str) -> Value {
    json!({"id": id, "subject": subject, "receivedDateTime": "2026-10-24T10:00:00Z",
           "from": {"emailAddress": {"address": sender}}, "body": {"content": "synthetic body"}})
}

fn jmap_entry(id: &str, sender: &str, subject: &str) -> Value {
    json!({"id": id, "subject": subject, "receivedAt": "2026-10-24T10:00:00Z",
           "from": [{"email":sender}], "bodyValues": {"a": {"value":"synthetic body"}}})
}

fn imap_interview() -> (u16, std::thread::JoinHandle<()>) {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(err)
                    if err.kind() == std::io::ErrorKind::WouldBlock
                        && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(err) => panic!("IMAP did not connect: {err}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        stream.write_all(b"* OK synthetic IMAP ready\r\n").unwrap();
        loop {
            let mut request = String::new();
            assert!(reader.read_line(&mut request).unwrap() > 0);
            let (tag, command) = request.trim_end().split_once(' ').unwrap();
            let upper = command.to_ascii_uppercase();
            let action = upper.split_whitespace().next().unwrap();
            let reply = match action {
                "CAPABILITY" => "* CAPABILITY IMAP4rev1\r\n".into(),
                "LOGIN" => String::new(),
                "EXAMINE" => {
                    assert!(matches!(
                        upper.as_str(),
                        "EXAMINE INBOX" | "EXAMINE \"INBOX\""
                    ));
                    "* FLAGS (\\Seen)\r\n* 1 EXISTS\r\n".into()
                }
                "SEARCH" => "* SEARCH 1\r\n".into(),
                "FETCH" => {
                    assert!(
                        upper.contains("BODY.PEEK[HEADER.FIELDS (MESSAGE-ID FROM SUBJECT DATE)]")
                    );
                    let headers = concat!(
                        "Message-ID: <imap-interview@example.com>\r\n",
                        "From: Talent <talent@imap.example.com>\r\n",
                        "Subject: =?utf-8?q?Next_steps=3A_technical_screen?=\r\n",
                        "Date: Sat, 24 Oct 2026 10:00:00 +0000\r\n\r\n",
                    );
                    format!("* 1 FETCH (BODY[HEADER.FIELDS (MESSAGE-ID FROM SUBJECT DATE)] {{{}}}\r\n{headers})\r\n", headers.len())
                }
                "LOGOUT" => {
                    let _ = stream
                        .write_all(format!("* BYE\r\n{tag} OK LOGOUT complete\r\n").as_bytes());
                    break;
                }
                _ => panic!("unexpected IMAP command: {command}"),
            };
            stream
                .write_all(format!("{reply}{tag} OK {action} complete\r\n").as_bytes())
                .unwrap();
        }
    });
    (port, server)
}

#[test]
fn the_mail_scan_limits_each_provider_to_received_inbox_metadata() {
    for role in ["personal", "corporate"] {
        let graph = Fixture::start(vec![reply(json!({"value": [
            graph_message("graph-interview", "recruiter@example.com", "Interview invite"),
            graph_message("graph-self", "ME@example.com", "Interview invite"),
        ]}))])
        .unwrap();
        let jmap = Fixture::start(vec![
            reply(json!({"methodResponses":[["Mailbox/query", {"ids":["box1"]}, "0"]]})),
            reply(json!({"methodResponses":[
                ["Email/query", {"ids":["jmap-interview","jmap-self","alert","application"],"total":4},"0"],
                ["Email/get", {"list":[
                    jmap_entry("jmap-interview", "talent@example.com", "Technical screen"),
                    jmap_entry("jmap-self", "ME@example.com", "Interview invite"),
                    jmap_entry("alert", "jobalerts-noreply@linkedin.com", "Interview invite"),
                    jmap_entry("application", "jobs-noreply@linkedin.com", "Interview invite"),
                ]},"1"],
            ]})),
        ]).unwrap();
        let session = Fixture::start(vec![reply(json!({
            "primaryAccounts":{"urn:ietf:params:jmap:mail":"account"},
            "apiUrl":jmap.url()
        }))])
        .unwrap();
        let imap = (role == "personal").then(imap_interview);
        let denied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        denied.set_nonblocking(true).unwrap();
        let mut accounts = format!(
            "accounts:\n- {{kind: graph, name: work, machine: corporate, api: '{}', token: 'env:SCAN_TOKEN', me: ['me@example.com']}}\n- {{kind: jmap, name: personal, session_url: '{}', token: 'env:SCAN_TOKEN', me: ['me@example.com']}}\n",
            graph.url(), session.url()
        );
        let port = imap
            .as_ref()
            .map_or_else(|| denied.local_addr().unwrap().port(), |(port, _)| *port);
        accounts.push_str(&format!("- {{kind: imap, name: bridge, host: 127.0.0.1, port: {port}, starttls: false, user: 'env:SCAN_TOKEN', password: 'env:SCAN_TOKEN'}}\n"));
        let home = mail_home(role, &accounts);
        let text = mail_scan(&home);
        if let Some((_, server)) = imap {
            server.join().unwrap();
        }
        assert!(
            !text.contains("account error") && !text.contains("(partial scan)"),
            "{text}"
        );
        let graph_requests = graph.seen();
        assert_eq!(graph_requests.len(), 1);
        let path = &graph_requests[0].path;
        assert!(
            path.starts_with("/v1/me/mailFolders/inbox/messages?"),
            "{path}"
        );
        assert!(path.contains("$select=id,internetMessageId,from,subject,receivedDateTime&"));
        let inbox = home.data.join("jobs/inbox.jsonl");
        if role == "corporate" {
            assert_eq!(
                denied.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
            assert!(session.seen().is_empty() && jmap.seen().is_empty());
            assert!(
                text.contains("1 message(s) from 1 of 1 account(s)")
                    && text.contains("interview=1"),
                "{text}"
            );
            assert!(!inbox.exists());
            continue;
        }
        assert!(
            text.contains("5 message(s) from 3 of 3 account(s)"),
            "{text}"
        );
        assert!(
            text.contains("linkedin_alert=1, linkedin_application=1, interview=3, other=0"),
            "{text}"
        );
        assert!(text.contains("3 interview or recruiter email(s)"), "{text}");
        assert!(!text.contains("LinkedIn alerts"), "{text}");
        let saved = fs::read_to_string(inbox).unwrap();
        let rows: Vec<Value> = saved
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(rows.len(), 3);
        for (id, domain, subject) in [
            ("graph-interview", "example.com", "Interview invite"),
            ("jmap-interview", "example.com", "Technical screen"),
            (
                "<imap-interview@example.com>",
                "imap.example.com",
                "Next steps: technical screen",
            ),
        ] {
            let row = rows.iter().find(|r| r["id"] == id).unwrap();
            assert_eq!(row["sender_domain"], domain);
            assert_eq!(row["subject"], subject);
        }
        assert!(!saved.contains("synthetic body"));
        assert_eq!(session.seen().len(), 1);
        let requests = jmap.seen();
        assert_eq!(requests.len(), 2);
        let calls = |n: usize| &requests[n].body.as_ref().unwrap()["methodCalls"];
        assert_eq!(calls(0)[0][0], "Mailbox/query");
        assert_eq!(calls(0)[0][1]["filter"], json!({"role":"inbox"}));
        assert_eq!(calls(1)[0][0], "Email/query");
        assert_eq!(calls(1)[0][1]["filter"]["inMailbox"], "box1");
        assert!(calls(1)[0][1]["filter"]["after"].is_string());
        assert_eq!(calls(1)[1][0], "Email/get");
        assert_eq!(
            calls(1)[1][1]["properties"],
            json!(["id", "messageId", "from", "subject", "receivedAt"])
        );
    }
}

#[test]
fn only_the_graph_and_bridge_invites_reach_the_interview_group() {
    use careerbrew_sources::{mail, transport::Transport};
    if std::env::var_os("SYNTHETIC_MAIL_READER").is_none() {
        let home = mail_home("personal", "accounts: []\n");
        let mut child = Command::new(std::env::current_exe().unwrap());
        common::base(&mut child, &home);
        let out = child
            .args([
                "--exact",
                "only_the_graph_and_bridge_invites_reach_the_interview_group",
            ])
            .env("SYNTHETIC_MAIL_READER", "synthetic")
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        return;
    }
    let token = "env:SYNTHETIC_MAIL_READER";
    let net = Transport::Network { deadline: None };
    let since = "2026-10-18T12:00:00Z";
    let graph = Fixture::start(vec![reply(
        json!({"value":[graph_message("g","recruiter@example.com","Interview invite")]}),
    )])
    .unwrap();
    let mut messages =
        mail::scan_graph(&json!({"api":graph.url(),"token":token}), since, &net, None)
            .unwrap()
            .messages;
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].sender, "recruiter@example.com");
    assert_eq!(messages[0].subject, "Interview invite");

    let api=Fixture::start(vec![
        reply(json!({"methodResponses":[["Mailbox/query",{"ids":["box"]},"0"]]})),
        reply(json!({"methodResponses":[["Email/query",{"ids":["a","b"],"total":2},"0"],["Email/get",{"list":[
        jmap_entry("a","jobalerts-noreply@linkedin.com","Interview invite"),
        jmap_entry("b","jobs-noreply@linkedin.com","Interview invite")]},"1"]]}))
    ]).unwrap();
    let session = Fixture::start(vec![reply(
        json!({"primaryAccounts":{"urn:ietf:params:jmap:mail":"account"},"apiUrl":api.url()}),
    )])
    .unwrap();
    let linked = mail::scan_jmap(
        &json!({"session_url":session.url(),"token":token}),
        since,
        &net,
        None,
    )
    .unwrap()
    .messages;
    assert_eq!(linked.len(), 2);
    assert_eq!(linked[0].sender, "jobalerts-noreply@linkedin.com");
    assert_eq!(linked[1].sender, "jobs-noreply@linkedin.com");
    messages.extend(linked);

    let (port, server) = imap_interview();
    let bridge = mail::scan_imap(
        &json!({"host":"127.0.0.1","port":port,"starttls":false,"user":token,"password":token}),
        "18-Oct-2026",
        None,
    )
    .unwrap()
    .messages;
    server.join().unwrap();
    assert_eq!(bridge.len(), 1);
    assert_eq!(bridge[0].sender, "talent@imap.example.com");
    assert_eq!(bridge[0].subject, "Next steps: technical screen");
    messages.extend(bridge);
    let groups = mail::classify(&messages);
    assert_eq!(groups["linkedin_alert"], json!(["a"]));
    assert_eq!(groups["linkedin_application"], json!(["b"]));
    assert_eq!(
        groups["interview"],
        json!(["g", "<imap-interview@example.com>"])
    );
}

#[test]
fn missing_jmap_inbox_stops_before_any_email_query() {
    let api = Fixture::start(vec![reply(json!({
        "methodResponses":[["Mailbox/query", {"ids":[]}, "0"]]
    }))])
    .unwrap();
    let session = Fixture::start(vec![reply(json!({
        "primaryAccounts":{"urn:ietf:params:jmap:mail":"account"},
        "apiUrl":api.url()
    }))])
    .unwrap();
    let home = mail_home(
        "personal",
        &format!(
        "accounts: [{{kind: jmap, name: test-jmap, session_url: '{}', token: 'env:SCAN_TOKEN'}}]\n",
        session.url()
    ),
    );
    let text = mail_scan(&home);
    assert!(
        text.starts_with("mail scan FAILED: no account was read"),
        "{text}"
    );
    assert!(
        text.contains("0 message(s) from 0 of 1 account(s)"),
        "{text}"
    );
    assert!(
        text.contains("(partial scan)") && text.contains("account error test-jmap: RuntimeError"),
        "{text}"
    );
    assert!(!home.data.join("jobs/inbox.jsonl").exists());
    let requests = api.seen();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].body.as_ref().unwrap()["methodCalls"][0][0],
        "Mailbox/query"
    );
}

fn mail_home(role: &str, mail: &str) -> common::Home {
    common::strict("2026-10-25T12:00:00Z");
    let home = common::prepare_setup(&common::Setup {
        id: "map-b2-mail",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    fs::write(home.data.join("machine.yaml"), format!("role: {role}\n")).unwrap();
    fs::write(home.data.join("mail.yaml"), mail).unwrap();
    home
}

fn mail_scan(home: &common::Home) -> String {
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, home);
    cmd.args(["mail", "scan"])
        .env("SCAN_TOKEN", "synthetic-mail-token");
    result(cmd, 0)
}

#[test]
fn proof_pack_keeps_accomplishment_text_in_the_page_and_out_of_summary_labels() {
    common::strict("2026-10-25T12:00:00Z");
    let home = common::prepare_setup(&common::Setup {
        id: "map-b2-pack-summary",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("profile.yaml", "public_repos: [example/open-tool]\n"),
            ("work/evidence.jsonl", concat!(
                "{\"id\":\"pr:1\",\"kind\":\"pr\",\"repo\":\"example/open-tool\",\"title\":\"perf: cut parser latency 40%\",\"url\":\"https://github.com/example/open-tool/pull/12\",\"at\":\"2026-09-01\",\"tags\":[\"impact\"],\"origin\":\"user\"}\n",
                "{\"id\":\"pr:2\",\"kind\":\"pr\",\"repo\":\"example/closed-tool\",\"title\":\"PROJ-77: migrate the billing queue\",\"url\":\"https://github.com/example/closed-tool/pull/9\",\"at\":\"2026-09-02\",\"tags\":[\"impact\"],\"origin\":\"user\"}\n",
            )),
        ],
    });
    let out = cli(&home, &["work", "linkedin", "--pack"], 0);
    let reports = home.data.join("out/reports");
    let html = fs::read_to_string(reports.join("latest.html")).unwrap();
    assert!(
        html.to_ascii_lowercase().contains("cut parser latency"),
        "{html}"
    );
    assert!(
        !out.to_ascii_lowercase().contains("cut parser latency"),
        "{out}"
    );
    let summary = fs::read_to_string(reports.join("latest.json")).unwrap();
    assert!(
        !summary.to_ascii_lowercase().contains("cut parser latency"),
        "{summary}"
    );
    let data: Value = serde_json::from_str(&summary).unwrap();
    assert_eq!(data["run"], "proof-pack");
    assert_eq!(data["counts"]["links_kept"], 1);
    assert_eq!(data["counts"]["held_links"], 1);
}

#[test]
fn a_blocked_proof_pack_leaves_no_report() {
    common::strict("2026-10-25T12:00:00Z");
    let home = common::prepare_setup(&common::Setup {
        id: "map-b2-pack-refused",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("profile.yaml", "sensitive: ['2026-09-01']\n"),
            ("work/evidence.jsonl", concat!(
                "{\"id\":\"note:synthetic\",\"kind\":\"note\",\"title\":\"Reduced parser latency\",",
                "\"at\":\"2026-09-01\",\"tags\":[\"impact\"],\"origin\":\"user\"}\n"
            )),
        ],
    });
    let reports = home.data.join("out/reports");
    for since in ["yesterday", "2026-13-01", "2026-9-1"] {
        let out = cli(&home, &["work", "linkedin", "--pack", "--since", since], 2);
        assert!(out.contains("--since takes a date as YYYY-MM-DD"), "{out}");
        assert!(!reports.exists() || fs::read_dir(&reports).unwrap().next().is_none());
    }
    let mut command = Command::new(common::BIN);
    common::base(&mut command, &home);
    let result = command
        .args(["work", "linkedin", "--pack"])
        .output()
        .unwrap();
    let out = String::from_utf8([result.stdout, result.stderr].concat()).unwrap();
    assert_eq!(result.status.code(), Some(2), "{out}");
    assert!(out.contains("proof pack blocked"), "{out}");
    assert!(!out.contains("2026-09-01"), "{out}");
    assert!(!reports.exists() || fs::read_dir(&reports).unwrap().next().is_none());
}

#[test]
fn plugin_install_rejects_bad_manifests_and_duplicate_ladders_and_detects_tampering() {
    let home = common::prepare_setup(&common::Setup {
        id: "map-b2-plugin-integrity",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("profile.yaml", "name: Synthetic Owner\nemployer: Example Workshop\nsensitive: [SyntheticProfileMarker]\n"),
            ("sensitive-terms.txt", "# Plain comment\nSyntheticUserMarker\n"),
        ],
    });
    let source = home.home.join("source");
    fs::create_dir(&source).unwrap();
    let manifest = source.join("careerbrew-plugin.yaml");
    let add = ["plugin", "add", source.to_str().unwrap()];
    fs::write(home.home.join("outside.md"), "out of scope\n").unwrap();
    for text in [
        "name: Bad Name\nversion: '1'\n",
        "name: sample\nversion: '1'\nprovides: {rules: ../outside.md}\n",
    ] {
        fs::write(&manifest, text).unwrap();
        assert!(cli(&home, &add, 2).contains("error:"));
        assert!(!home.data.join("plugins/sample").exists());
    }
    let config = |name| {
        format!(
        "name: {name}\nversion: '1'\nprovides: {{rules: rules.md, ladders: ladder.yaml}}\nsensitive_terms: terms.txt\npolicy: {{allowed_routes: [local]}}\n"
    )
    };
    fs::write(&manifest, config("sample")).unwrap();
    fs::write(source.join("rules.md"), "original\n").unwrap();
    fs::write(source.join("terms.txt"), "SyntheticPluginMarker\n").unwrap();
    fs::write(
        source.join("ladder.yaml"),
        "id: synthetic-ladder\nlevels: [L1]\ncompetencies:\n- {id: craft, name: Craft, weight: 1, signals: {}, expect: {L1: 1}}\n",
    )
    .unwrap();
    cli(&home, &add, 0);
    let policy = |output: &str| -> Value {
        let line = output
            .lines()
            .find_map(|line| line.strip_prefix("effective policy: "))
            .expect("plugin list prints an effective policy");
        serde_json::from_str(line).unwrap()
    };
    let listed = cli(&home, &["plugin", "list"], 0);
    assert!(listed.contains("exec=False"), "{listed}");
    assert_eq!(policy(&listed)["allowed_routes"], json!(["local"]));
    let lock: Value =
        serde_json::from_slice(&fs::read(home.data.join("plugins.lock.json")).unwrap()).unwrap();
    assert_eq!(lock["plugins"]["sample"]["origin"], "plugin:sample");
    assert!(cli(&home, &["ladder", "list"], 0).lines().any(|line| line
        .starts_with("synthetic-ladder ")
        && line.ends_with("origin=plugin:sample")));
    assert!(cli(&home, &["plugin", "verify"], 0).contains("ok  sample"));
    let draft = home.home.join("draft.md");
    let scan = ["privacy", "scan", "--file", draft.to_str().unwrap()];
    for term in [
        "Synthetic Owner",
        "Example Workshop",
        "SyntheticProfileMarker",
        "SyntheticUserMarker",
        "SyntheticPluginMarker",
    ] {
        fs::write(&draft, term).unwrap();
        let text = cli(&home, &scan, 1);
        assert!(
            text.contains("1 finding(s)") && !text.contains(term),
            "{text}"
        );
    }
    fs::write(&draft, "# Plain comment").unwrap();
    assert!(cli(&home, &scan, 0).contains("0 finding(s)"));
    fs::write(home.data.join("sensitive-terms.txt"), "Plain comment\n").unwrap();
    assert!(cli(&home, &scan, 1).contains("1 finding(s)"));
    fs::write(&manifest, config("second")).unwrap();
    assert!(cli(&home, &add, 2).contains("conflicts"));
    assert!(!home.data.join("plugins/second").exists());
    fs::write(home.data.join("plugins/sample/rules.md"), "changed\n").unwrap();
    assert!(cli(&home, &["plugin", "verify"], 1).contains("TAMPERED  sample"));
    cli(&home, &["plugin", "remove", "sample"], 0);
    let listed = cli(&home, &["plugin", "list"], 0);
    assert!(listed.contains("no plugins installed"), "{listed}");
    assert_eq!(policy(&listed).get("allowed_routes"), Some(&Value::Null));
    assert!(!cli(&home, &["ladder", "list"], 0).contains("synthetic-ladder"));
    assert!(!home.data.join("plugins/sample").exists());
}

#[test]
fn a_legacy_backup_restores_before_verify_rejects_flipped_or_appended_bytes() {
    let home = common::prepare_setup(&common::Setup {
        id: "map-b2-legacy-backup",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("profile.yaml", "name: Synthetic Archive Name\n"),
        ],
    });
    let old = careerbrew_vault::synthetic_transfer::write_legacy_fixture(
        &home.data,
        Path::new(&home.key),
        &[home.home.join("archives")],
        "20261225T000000Z",
    )
    .unwrap();
    let archive = old[0].to_str().unwrap();
    let payload = fs::read(archive).unwrap();
    assert!(payload.starts_with(b"gAAAAA"), "expected a Fernet archive");
    assert!(!String::from_utf8_lossy(&payload).contains("Synthetic Archive Name"));
    let verify = ["backup", "verify", archive];
    let count = |out: &str| {
        let (before, _) = out.rsplit_once(" file(s)").unwrap();
        let files = before
            .split_whitespace()
            .next_back()
            .unwrap()
            .parse::<usize>()
            .unwrap();
        assert!(files > 0, "{out}");
        files
    };
    let verified = cli(&home, &verify, 0);
    assert!(verified.contains("hash matches"));
    let dest = home.home.join("restored");
    let restored = cli(
        &home,
        &["backup", "restore", archive, dest.to_str().unwrap()],
        0,
    );
    assert_eq!(count(&verified), count(&restored));
    assert_eq!(
        fs::read_to_string(dest.join("profile.yaml")).unwrap(),
        "name: Synthetic Archive Name\n"
    );
    let mut flipped = payload.clone();
    flipped[50] ^= 1;
    for corrupted in [flipped, [payload.as_slice(), b"x"].concat()] {
        fs::write(archive, corrupted).unwrap();
        assert!(cli(&home, &verify, 2).contains("failed verification"));
    }
}

#[test]
fn the_event_writer_keeps_counts_and_drops_free_text() {
    struct Clock;
    impl careerbrew_vault::events::Clock for Clock {
        fn stamp(&self) -> String {
            "2026-10-25T12:00:00Z".into()
        }
        fn version(&self) -> String {
            "0.0.0".into()
        }
    }
    let home = tempfile::tempdir().unwrap();
    let fields = careerbrew_setup::value::to_canon(&json!({
        "status":"ok", "command":"jobs.scan", "title":TERM, "error":"Has Spaces And Text", "n":3
    }));
    careerbrew_vault::events::emit(home.path(), Some("on"), "x", &fields, &Clock).unwrap();
    let log = fs::read_to_string(home.path().join("logs/events.jsonl")).unwrap();
    let row: Value = serde_json::from_str(&log).unwrap();
    assert_eq!(row["event"], "x");
    assert_eq!(row["n"], 3);
    assert!(
        row.get("title").is_none() && row.get("error").is_none(),
        "{log}"
    );
}

#[test]
fn a_corporate_profession_check_leaves_the_job_data_absent() {
    common::strict("2026-12-21T10:00:00-05:00");
    let mut home = common::prepare_setup(&common::Setup {
        id: "map-b2-profession-corporate",
        cli: &[],
        files: &[(".plaintext", ""), ("machine.yaml", "role: corporate\n")],
    });
    common::fake_tools(
        &mut home,
        &[(
            "node",
            "here=${0%/*}\ncat > \"$here/request.json\"\ncat \"$here/postings.json\"",
        )],
    );
    let bin = home._dir.path().join("fake-bin");
    let fixture: Value = serde_json::from_str(include_str!(
        "../../web/tests/fixtures/profession-public-populated.json"
    ))
    .unwrap();
    fs::write(bin.join("postings.json"), fixture["postings"].to_string()).unwrap();
    let checkout = home.home.join("posting-checkout");
    fs::create_dir_all(checkout.join("templates")).unwrap();
    fs::write(checkout.join("package.json"), "{}\n").unwrap();
    fs::write(
        checkout.join("templates/portals.example.yml"),
        "tracked_companies:\n- {name: Sample board, provider: sample}\n",
    )
    .unwrap();
    common::with_env(
        &mut home,
        "CAREERBREW_CAREER_OPS_DIR",
        checkout.to_str().unwrap(),
    );
    let empty = home.home.join("corporate-http-fixtures");
    fs::create_dir(&empty).unwrap();
    common::with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        empty.to_str().unwrap(),
    );
    let args = [
        "jobs",
        "profession",
        "check",
        "--from",
        "software developer",
        "--to",
        "AI engineer",
        "--place",
        "remote",
        "--meaning",
        "AI engineer=ai engineer@15-2051.00",
    ];
    #[cfg(target_os = "linux")]
    let text = {
        let path = home.home.join("corporate-file-access.log");
        let mut trace = Command::new("/usr/bin/strace");
        common::base(&mut trace, &home);
        trace
            .args(["-f", "-s", "4096", "-e", "trace=%file,connect", "-o"])
            .arg(&path)
            .arg(common::BIN)
            .args(args);
        let text = result(trace, 2);
        let accesses = fs::read_to_string(path).unwrap();
        // A missing fixture can be handled as an unavailable source. Check the
        // attempted lookup even when the command later gives the right refusal.
        assert!(
            !accesses.contains(empty.to_str().unwrap()),
            "corporate run looked up an HTTP fixture"
        );
        assert!(
            !accesses
                .lines()
                .any(|line| line.contains("connect(") && line.contains("sa_family=AF_INET")),
            "corporate run tried a network connection"
        );
        text
    };
    #[cfg(not(target_os = "linux"))]
    let text = cli(&home, &args, 2);
    assert!(text.contains("personal-only"), "{text}");
    assert!(!bin.join("request.json").exists());
    assert!(!home.data.join("cache").exists());
    assert!(!home.data.join("jobs").exists());

    // The same checkout and command reach the public reader in a personal home.
    fs::write(home.data.join("machine.yaml"), "role: personal\n").unwrap();
    common::with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        common::repo().join("tests/fixtures/http").to_str().unwrap(),
    );
    cli(&home, &args, 0);
    assert!(bin.join("request.json").is_file());
    assert_eq!(fs::read_dir(home.data.join("cache")).unwrap().count(), 3);
}
