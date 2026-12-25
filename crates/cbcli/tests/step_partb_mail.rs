//! `mail scan` against made-up mail servers on this machine (#2088).
//! The assertions read the requests and the saved inbox, which a recorded
//! answer cannot show.
mod common;

use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    process::Command,
    sync::{Arc, Mutex},
    thread,
};

type Log = Arc<Mutex<Vec<String>>>;

/// Serve each connection on its own thread and keep what the client sent.
fn listen(handle: impl Fn(TcpStream, &Log) + Send + Sync + 'static) -> (u16, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = Log::default();
    let (seen, handle) = (log.clone(), Arc::new(handle));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let (seen, handle) = (seen.clone(), handle.clone());
            thread::spawn(move || handle(stream.unwrap(), &seen));
        }
    });
    (port, log)
}

/// A JSON mail API. `answer` gets the path, the request body and the base URL.
fn api(answer: impl Fn(&str, &Value, &str) -> Value + Send + Sync + 'static) -> (String, Log) {
    let base = Arc::new(Mutex::new(String::new()));
    let own = base.clone();
    let (port, log) = listen(move |mut stream, log| {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut head = String::new();
        reader.read_line(&mut head).unwrap();
        let path = head.split(' ').nth(1).unwrap().to_owned();
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().unwrap();
                }
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
        log.lock().unwrap().push(path.clone());
        let text = answer(&path, &body, &own.lock().unwrap()).to_string();
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len()).unwrap();
    });
    *base.lock().unwrap() = format!("http://127.0.0.1:{port}");
    let url = base.lock().unwrap().clone();
    (url, log)
}

/// An IMAP server with `count` messages; `header` gives each one's header block.
fn imap(count: usize, header: fn(usize) -> String) -> (u16, Log) {
    listen(move |mut stream, log| {
        stream.write_all(b"* OK ready\r\n").unwrap();
        let reader = BufReader::new(stream.try_clone().unwrap());
        for line in reader.lines().map_while(Result::ok) {
            let mut words = line.splitn(3, ' ');
            let (tag, verb) = (words.next().unwrap(), words.next().unwrap_or(""));
            let rest = words.next().unwrap_or("");
            log.lock().unwrap().push(format!("{verb} {rest}"));
            let data = match verb {
                "STARTTLS" => {
                    let _ = write!(stream, "{tag} NO not offered\r\n");
                    continue;
                }
                "EXAMINE" => format!("* {count} EXISTS\r\n"),
                "SEARCH" => {
                    let ids = (1..=count).map(|id| format!(" {id}")).collect::<String>();
                    format!("* SEARCH{ids}\r\n")
                }
                "FETCH" => {
                    let id: usize = rest.split(' ').next().unwrap().parse().unwrap();
                    let text = header(id);
                    format!("* {id} FETCH (BODY[HEADER.FIELDS (MESSAGE-ID FROM SUBJECT DATE)] {{{}}}\r\n{text})\r\n", text.len())
                }
                _ => String::new(),
            };
            if write!(stream, "{data}{tag} OK done\r\n").is_err() {
                break;
            }
        }
    })
}

fn graph_account(name: &str, api: &str) -> Value {
    json!({"name": name, "kind": "graph", "token": "env:CB_MAIL", "api": api})
}

fn jmap_account(name: &str, api: &str) -> Value {
    json!({"name": name, "kind": "jmap", "token": "env:CB_MAIL", "session_url": format!("{api}/jmap/session")})
}

fn imap_account(name: &str, port: u16) -> Value {
    json!({"name": name, "kind": "imap", "host": "127.0.0.1", "port": port, "user": "env:CB_MAIL", "password": "env:CB_MAIL", "starttls": false})
}

/// Run one `mail scan` in a new home; the second value is the saved inbox.
fn scan(accounts: &[Value], files: &[(&str, &str)]) -> (String, Vec<Value>) {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    fs::create_dir_all(&data).unwrap();
    let config = json!({"accounts": accounts}).to_string();
    let base = [
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\n"),
        ("mail.yaml", config.as_str()),
    ];
    for (name, text) in base.iter().chain(files) {
        fs::write(data.join(name), text).unwrap();
    }
    let output = Command::new(common::BIN)
        .env_clear()
        .current_dir(common::repo())
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir.path())
        .env("CAREERBREW_HOME", &data)
        .env("CAREERBREW_KEY_FILE", dir.path().join("backup.key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("DO_NOT_TRACK", "1")
        .env("CB_MAIL", "test-value")
        .args(["mail", "scan", "--days", "7"])
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let inbox = fs::read_to_string(data.join("jobs/inbox.jsonl")).unwrap_or_default();
    let rows = inbox
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    (stdout, rows)
}

fn graph_row(id: &str, sender: &str, subject: &str) -> Value {
    json!({"id": id, "subject": subject, "from": {"emailAddress": {"address": sender}}, "receivedDateTime": "2026-10-17T10:00:00Z"})
}

fn jmap_row(id: &str, sender: &str, subject: &str) -> Value {
    json!({"id": id, "subject": subject, "from": [{"email": sender}], "receivedAt": "2026-10-17T10:00:00Z"})
}

/// The session and inbox answers, then `page(position)` for each query.
fn jmap_api(page: impl Fn(&Value) -> (Vec<Value>, usize) + Send + Sync + 'static) -> (String, Log) {
    api(move |path, body, base| {
        if path == "/jmap/session" {
            return json!({"primaryAccounts": {"urn:ietf:params:jmap:mail": "a"}, "apiUrl": format!("{base}/api")});
        }
        let args = &body["methodCalls"][0][1];
        if body["methodCalls"][0][0] == "Mailbox/query" {
            assert_eq!(args["filter"], json!({"role": "inbox"}));
            return json!({"methodResponses": [["Mailbox/query", {"ids": ["box1"]}, "0"]]});
        }
        assert_eq!(args["filter"]["inMailbox"], "box1");
        assert!(args["filter"]["after"].is_string());
        let (rows, total) = page(args);
        let ids = rows.iter().map(|row| row["id"].clone()).collect::<Vec<_>>();
        json!({"methodResponses": [
            ["Email/query", {"position": args["position"], "ids": ids, "limit": 60, "total": total}, "0"],
            ["Email/get", {"list": rows}, "1"]]})
    })
}

const INBOX: &str = "/me/mailFolders/inbox/messages?";

#[test]
fn graph_follows_the_full_link_up_to_five_pages() {
    for (pages, expected, cut) in [(2, 200, false), (5, 500, false), (6, 500, true)] {
        let (url, log) = api(move |path, _, base| {
            let page: usize = path
                .split_once("skiptoken=page%2B")
                .map_or(0, |(_, n)| n.parse().unwrap());
            let rows = (0..100)
                .map(|i| {
                    let subject = if page == 1 && i == 0 {
                        "Interview invite"
                    } else {
                        ""
                    };
                    graph_row(&format!("graph-{page}-{i}"), "a@example.com", subject)
                })
                .collect::<Vec<_>>();
            let mut result = json!({"value": rows});
            if page + 1 < pages {
                result["@odata.nextLink"] =
                    json!(format!("{base}{INBOX}$skiptoken=page%2B{}", page + 1));
            }
            result
        });
        let (out, _) = scan(&[graph_account("test inbox", &url)], &[]);
        let seen = log.lock().unwrap().clone();
        assert_eq!(seen.len(), pages.min(5));
        assert!(seen[0].starts_with(INBOX), "{}", seen[0]);
        for (page, path) in seen.iter().enumerate().skip(1) {
            assert_eq!(path, &format!("{INBOX}$skiptoken=page%2B{page}"));
        }
        assert!(out.contains(&format!("{expected} message(s)")), "{out}");
        assert!(out.contains("interview=1"), "{out}");
        assert_eq!(out.contains("test inbox (cut at 500)"), cut, "{out}");
    }
}

#[test]
fn graph_never_sends_its_token_to_another_origin() {
    let (other, elsewhere) = api(|_, _, _| json!({"value": []}));
    let next = format!("{other}/messages");
    let (url, log) = api(move |_, _, _| json!({"value": [], "@odata.nextLink": next}));
    let (out, _) = scan(&[graph_account("test inbox", &url)], &[]);
    assert_eq!(log.lock().unwrap().len(), 1);
    assert!(elsewhere.lock().unwrap().is_empty());
    assert!(out.contains("account error test inbox"), "{out}");
}

#[test]
fn jmap_advances_by_ids_when_the_server_uses_a_smaller_page() {
    for (total, expected, cut) in [(120, 120, false), (300, 300, false), (301, 300, true)] {
        let positions = Arc::new(Mutex::new(Vec::new()));
        let seen = positions.clone();
        let (url, _) = jmap_api(move |args| {
            let position = args["position"].as_u64().unwrap() as usize;
            seen.lock().unwrap().push(position);
            let rows = (position..total.min(position + 60))
                .map(|i| {
                    let subject = if i == 60 { "Interview invite" } else { "" };
                    jmap_row(&format!("jmap-{i}"), "a@example.com", subject)
                })
                .collect();
            (rows, total)
        });
        let (out, _) = scan(&[jmap_account("test inbox", &url)], &[]);
        let wanted = (0..expected).step_by(60).collect::<Vec<_>>();
        assert_eq!(*positions.lock().unwrap(), wanted);
        assert!(out.contains(&format!("{expected} message(s)")), "{out}");
        assert!(out.contains("interview=1"), "{out}");
        assert_eq!(out.contains("test inbox (cut at 300)"), cut, "{out}");
    }
}

#[test]
fn imap_warns_only_when_matching_ids_exceed_its_cap() {
    for count in [200, 201] {
        let (port, log) = imap(count, |_| "Subject: Other\r\n\r\n".into());
        let (out, _) = scan(&[imap_account("test inbox", port)], &[]);
        let fetched = log
            .lock()
            .unwrap()
            .iter()
            .filter_map(|line| line.strip_prefix("FETCH "))
            .map(|rest| {
                assert!(rest.contains("(BODY.PEEK[HEADER.FIELDS"), "{rest}");
                rest.split(' ').next().unwrap().parse().unwrap()
            })
            .collect::<Vec<usize>>();
        assert_eq!(fetched, (count - 199..=count).collect::<Vec<_>>(), "{out}");
        assert_eq!(
            out.contains("test inbox (cut at 200)"),
            count > 200,
            "{out}"
        );
    }
}

fn proton(id: usize) -> String {
    match id {
        1 => "Message-ID: <p1@proton.me>\r\nFrom: Talent <talent@cedarco.example.com>\r\nSubject: =?utf-8?q?Next_steps=3A_technical_screen?=\r\nDate: Fri, 17 Oct 2026 10:00:00 -0400\r\n\r\n",
        _ => "Message-ID: <p2@proton.me>\r\nFrom: news@example.com\r\nSubject: Weekly digest\r\nDate: Fri, 17 Oct 2026 11:00:00 -0400\r\n\r\n",
    }
    .into()
}

#[test]
fn graph_jmap_and_imap_give_metadata_that_is_grouped() {
    let (graph, _) = api(|_, _, _| {
        serde_json::from_str(include_str!(
            "../../../tests/fixtures/http/graph.microsoft.com/v1.0_me_mailFolders_inbox_messages.json"
        ))
        .unwrap()
    });
    let (jmap, _) = jmap_api(|_| {
        let rows = vec![
            jmap_row("j1", "jobalerts-noreply@linkedin.com", "Your job alert"),
            jmap_row(
                "j2",
                "jobs-noreply@linkedin.com",
                "Your application was sent",
            ),
        ];
        (rows, 2)
    });
    let (port, log) = imap(2, proton);
    let accounts = [
        graph_account("work", &graph),
        jmap_account("fastmail", &jmap),
        imap_account("proton", port),
    ];
    let (out, inbox) = scan(&accounts, &[]);
    assert!(
        out.contains("linkedin_alert=1, linkedin_application=1, interview=2"),
        "{out}"
    );
    assert!(!out.contains("LinkedIn alerts"), "{out}");
    assert!(out.contains("2 interview or recruiter email"), "{out}");
    let found = inbox
        .iter()
        .map(|row| {
            (
                row["sender_domain"].as_str().unwrap(),
                row["subject"].as_str().unwrap(),
            )
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert!(
        found.contains(&("cedarco.example.com", "Next steps: technical screen")),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|(domain, subject)| *domain == "northco.example.com"
                && subject.starts_with("Interview invite")),
        "{found:?}"
    );
    let seen = log.lock().unwrap().clone();
    assert!(
        seen.iter()
            .any(|line| line.starts_with("EXAMINE") && line.contains("INBOX")),
        "{seen:?}"
    );
    assert!(
        !seen.iter().any(|line| line.starts_with("SELECT")),
        "{seen:?}"
    );
    assert!(seen.last().unwrap().starts_with("LOGOUT"), "{seen:?}");
}

#[test]
fn imap_asks_for_starttls_unless_it_is_off() {
    let (port, log) = imap(1, proton);
    let mut account = imap_account("proton", port);
    account.as_object_mut().unwrap().remove("starttls");
    let (out, _) = scan(&[account], &[]);
    let seen = log.lock().unwrap().clone();
    assert!(
        seen.iter().any(|line| line.starts_with("STARTTLS")),
        "{seen:?}"
    );
    assert!(
        !seen.iter().any(|line| line.starts_with("LOGIN")),
        "{seen:?}"
    );
    assert!(out.contains("account error proton"), "{out}");
}

#[test]
fn a_corporate_machine_reads_only_corporate_accounts() {
    let (work, work_log) = api(|_, _, _| json!({"value": []}));
    let (personal, personal_log) = api(|_, _, _| json!({"value": []}));
    let mut corporate = graph_account("work", &work);
    corporate["machine"] = json!("corporate");
    let (out, _) = scan(
        &[corporate, graph_account("personal", &personal)],
        &[("machine.yaml", "role: corporate\nlabel: corporate\n")],
    );
    assert!(out.contains("from 1 account(s)"), "{out}");
    assert_eq!(work_log.lock().unwrap().len(), 1);
    assert!(personal_log.lock().unwrap().is_empty());
}

#[test]
fn only_interview_subjects_reach_the_inbox() {
    const INVITES: [&str; 10] = [
        "Your interviews are scheduled",
        "Interviewing with us: schedule",
        "Interview invite",
        "Recruiter call",
        "Phone screen",
        "Technical screen",
        "On-site schedule",
        "Coding challenge",
        "Job offer",
        "Your offer letter",
    ];
    const OTHER: [&str; 10] = [
        "Our best offer",
        "Product availability update",
        "Try Recruiter Lite free",
        "Next steps on your application",
        "Limited time offer",
        "New product availability",
        "Recruiter newsletter",
        "Next steps",
        "Your weekly digest",
        "Free trial",
    ];
    let (url, _) = api(|_, _, _| {
        let rows = INVITES
            .iter()
            .chain(&OTHER)
            .enumerate()
            .map(|(i, subject)| graph_row(&i.to_string(), "a@example.com", subject))
            .collect::<Vec<_>>();
        json!({"value": rows})
    });
    let (_, inbox) = scan(&[graph_account("test", &url)], &[]);
    let found = inbox
        .iter()
        .map(|row| row["subject"].as_str().unwrap())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(found, INVITES.into_iter().collect());
}

#[test]
fn only_received_inbox_mail_is_read() {
    let (graph, _) = api(|path, _, _| {
        assert!(path.starts_with(INBOX), "{path}");
        json!({"value": [
            graph_row("inbox", "a@example.com", "Interview invite"),
            graph_row("copy", "ME@example.com", "Re: Interview")]})
    });
    let (jmap, _) = jmap_api(|_| {
        let rows = vec![
            jmap_row("inbox", "a@example.com", "Interview invite"),
            jmap_row("copy", "ME@example.com", "Re: Interview"),
        ];
        (rows, 2)
    });
    for mut account in [
        graph_account("work", &graph),
        jmap_account("fastmail", &jmap),
    ] {
        account["me"] = json!(["me@example.com"]);
        let (out, inbox) = scan(&[account], &[]);
        assert!(out.contains("1 message(s)"), "{out}");
        assert!(!out.contains("account error"), "{out}");
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0]["id"], "inbox");
    }
}

#[test]
fn a_missing_inbox_never_falls_back_to_all_mail() {
    let (url, log) = api(|path, body, base| {
        if path == "/jmap/session" {
            return json!({"primaryAccounts": {"urn:ietf:params:jmap:mail": "a"}, "apiUrl": format!("{base}/api")});
        }
        assert_eq!(body["methodCalls"][0][0], "Mailbox/query");
        json!({"methodResponses": [["Mailbox/query", {"ids": []}, "0"]]})
    });
    let (out, inbox) = scan(&[jmap_account("fastmail", &url)], &[]);
    assert!(
        out.contains("account error fastmail: RuntimeError"),
        "{out}"
    );
    assert!(inbox.is_empty());
    assert_eq!(*log.lock().unwrap(), ["/jmap/session", "/api"]);
}
