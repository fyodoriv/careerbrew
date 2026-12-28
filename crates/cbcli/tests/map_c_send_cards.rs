//! Unit-map proofs for `cards publish`, `work linkedin` and the IMAP mail
//! read (#2088). Every address is local and every name is made up.

mod port_home;

use careerbrew_vault::store::Store;
use port_home::Home;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

const NOW: &str = "2026-10-25T12:00:00Z";
const UNREADABLE: &str =
    "Warning: application log unreadable. Skipped the applied-company check.\n";
/// A synthetic key: the bytes 0 to 31.
const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

// --- public cards ---

/// A home that seals what it writes.
fn sealed_home(files: &[(&str, &str)]) -> Home {
    let home = Home::new(files);
    std::fs::remove_file(home.data.join(".plaintext")).unwrap();
    home
}

fn card(question: &str) -> Value {
    let body = ["word"; 40].join(" ");
    let explanation = [
        "## In plain words",
        "## How it works",
        "## Example",
        "## Common mistakes",
        "## In the interview",
    ]
    .map(|section| format!("{section}\n{body}"))
    .join("\n\n");
    json!({"source_id": "0123456789ab", "question": question,
        "answer": "A tree where each parent is ordered before its children.",
        "topic": "computer science", "tags": ["heap"], "explanation": explanation})
}

/// `cards publish` of these questions into a deck of its own.
fn publish(home: &Home, questions: &[&str], flags: &[&str]) -> port_home::Ran {
    let rows: Vec<Value> = questions.iter().map(|q| card(q)).collect();
    let input = home.base.join("in.json");
    std::fs::write(&input, json!({ "cards": rows }).to_string()).unwrap();
    let deck = home.base.join("public-cards");
    let mut args = vec!["cards", "publish", input.to_str().unwrap()];
    args.extend_from_slice(flags);
    let envs = [("CAREERBREW_PUBLIC_CARDS", deck.to_str().unwrap())];
    home.run_with(NOW, &envs, &args)
}

#[test]
fn an_odd_application_log_row_is_skipped_and_the_other_rows_still_count() {
    let rows = "[\"not a row\"]\n{\"company\": \"Quillbox\"}\n";
    let home = Home::new(&[("jobs/applications.jsonl", rows)]);
    let (code, out, err) = publish(&home, &["How does Quillbox index rows?"], &["--dry-run"]);
    assert_eq!(code, 1, "{out}{err}");
    let said = format!("{out}{err}");
    assert!(
        said.contains("names a company from your applications"),
        "{said}"
    );
    assert!(err.is_empty(), "{err}");
}

#[test]
fn an_unreadable_application_log_warns_once_and_publish_goes_on() {
    for log in ["{broken\n", "invalid synthetic row\n"] {
        let home = Home::new(&[("jobs/applications.jsonl", log)]);
        let cards = ["What is a heap?", "What is a queue?"];
        let (code, out, err) = publish(&home, &cards, &["--dry-run"]);
        assert_eq!((code, err.as_str()), (0, UNREADABLE), "{out}");
        assert!(out.starts_with("dry run: 2 public card(s)"), "{out}");
        let (code, out, err) = publish(&home, &cards, &[]);
        assert_eq!((code, err.as_str()), (0, UNREADABLE), "{out}");
        assert!(out.starts_with("published 2 card(s)"), "{out}");
    }
}

#[test]
fn a_jobs_path_that_is_a_file_warns_and_a_missing_log_is_silent() {
    let home = Home::new(&[("jobs", "not a folder\n")]);
    let (code, out, err) = publish(&home, &["What is a heap?"], &["--dry-run"]);
    assert_eq!((code, err.as_str()), (0, UNREADABLE), "{out}");
    let home = Home::new(&[]);
    let (code, out, err) = publish(&home, &["What is a heap?"], &["--dry-run"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
}

#[test]
fn a_sealed_application_log_with_no_key_warns_and_makes_no_key() {
    let home = sealed_home(&[]);
    let log = home.data.join("jobs/applications.jsonl");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    let keys = |_: bool| Ok(KEY.to_owned());
    Store::new(&home.data, true, &keys)
        .write_text(&log, "{\"company\": \"Quillbox\"}\n")
        .unwrap();
    assert!(std::fs::read(&log)
        .unwrap()
        .starts_with(careerbrew_vault::MAGIC));
    let (code, out, err) = publish(&home, &["What is a heap?"], &["--dry-run"]);
    assert_eq!((code, err.as_str()), (0, UNREADABLE), "{out}");
    assert!(out.starts_with("dry run: 1 public card(s)"), "{out}");
    assert!(!home.base.join("backup.key").exists());
}

// --- LinkedIn draft privacy ---

fn evidence(titles: &[&str]) -> String {
    titles
        .iter()
        .enumerate()
        .map(|(n, title)| {
            let row = json!({"id": format!("note:{n}"), "kind": "note", "title": title,
                "impact": "cut errors 40%", "at": "2026-09-23", "tags": ["impact"],
                "origin": "user"});
            format!("{row}\n")
        })
        .collect()
}

#[test]
fn the_last_leak_check_blocks_a_term_that_the_scrub_leaves() {
    // The scrub takes a space only where the term has one. The check takes
    // any separator, so only the check sees this spelling.
    let rows = evidence(&["Shipped the Zor blax rollout to all regions"]);
    let home = Home::new(&[
        ("work/evidence.jsonl", rows.as_str()),
        ("sensitive-terms.txt", "Zorblax\n"),
    ]);
    let (code, out, err) = home.run_with(NOW, &[], &["work", "linkedin"]);
    assert_eq!(code, 2, "{out}{err}");
    assert!(
        out.contains("LinkedIn block blocked: 1 item(s)"),
        "{out}{err}"
    );
    assert!(!format!("{out}{err}").contains("blax"), "{out}{err}");
    assert!(!home.data.join("out/linkedin.md").exists());
}

/// Appends plain text after the sealed bytes, as `printf >>` does.
fn append(path: &std::path::Path, line: &str) {
    let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    file.write_all(line.as_bytes()).unwrap();
}

fn block(home: &Home) -> String {
    let (code, out, err) = home.run_with(NOW, &[], &["work", "linkedin"]);
    assert_eq!(code, 0, "{out}{err}");
    home.read("out/linkedin.md")
}

#[test]
fn a_term_appended_to_the_sealed_terms_file_is_scrubbed_from_the_block() {
    // With and without base64 padding at the end of the sealed token.
    for seed in ["", "# names that must never leave careerbrew\n"] {
        let rows = evidence(&["Launched the Zorblax-Gateway rollout to all regions"]);
        let home = sealed_home(&[("work/evidence.jsonl", rows.as_str())]);
        std::fs::write(home.base.join("backup.key"), KEY).unwrap();
        let keys = |_: bool| Ok(KEY.to_owned());
        let terms = home.data.join("sensitive-terms.txt");
        Store::new(&home.data, true, &keys)
            .write_text(&terms, seed)
            .unwrap();
        let raw = std::fs::read(&terms).unwrap();
        assert!(raw.starts_with(careerbrew_vault::MAGIC));
        assert_eq!(raw.ends_with(b"="), seed.is_empty());
        append(&terms, "Zorblax\n");
        let text = block(&home);
        assert!(text.contains("rollout to all regions"), "{text}");
        assert!(!text.contains("Zorblax"), "{text}");
    }
}

static PROOF_ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn public_technical_words_leave_no_hold_reason() {
    let _guard = PROOF_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let rows = evidence(&[
        "Migrated services to gRPC",
        "Added server-side rendering",
        "Built an event-driven pipeline",
        "Shipped the iPhone app",
    ]);
    let home = Home::new(&[("work/evidence.jsonl", &rows)]);
    let _state = home.front(NOW);
    let pack = careerbrew_career::linkedin::proof_pack::build(&home.base, "", None, true).unwrap();
    assert_eq!(pack.rows.len(), 4);
    for row in pack.rows {
        assert!(!row.text.is_empty() && row.why.is_empty(), "{}", row.why);
    }
    assert!(
        careerbrew_policy::allow::public_suspects("gRPC iPhone event-driven server-side")
            .is_empty()
    );
}

#[test]
fn a_rewrite_seals_the_appended_terms_and_both_are_still_scrubbed() {
    let rows = evidence(&[
        "Moved the Alphacode service to the new queue",
        "Retired the Betacode service from the old cluster",
    ]);
    let home = sealed_home(&[("work/evidence.jsonl", rows.as_str())]);
    std::fs::write(home.base.join("backup.key"), KEY).unwrap();
    let keys = |_: bool| Ok(KEY.to_owned());
    let store = Store::new(&home.data, true, &keys);
    let read = |path: &std::path::Path| store.read_text(path, None, true).unwrap().unwrap();
    let terms = home.data.join("sensitive-terms.txt");
    store.write_text(&terms, "Alphacode\n").unwrap();
    append(&terms, "Betacode\n");
    assert_eq!(read(&terms), "Alphacode\nBetacode\n");
    store.write_text(&terms, &read(&terms)).unwrap();
    let _guard = PROOF_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let _state = home.front(NOW);
    assert_eq!(
        careerbrew_setup::redaction::sensitive_terms(&home.data, &[]).unwrap(),
        ["Alphacode", "Betacode"]
    );
    let raw = std::fs::read(&terms).unwrap();
    assert!(raw.starts_with(careerbrew_vault::MAGIC));
    assert!(!raw.windows(8).any(|w| w == b"Betacode"));
    let text = block(&home);
    assert!(
        text.contains("new queue") && text.contains("Retired"),
        "{text}"
    );
    assert!(
        !text.contains("Alphacode") && !text.contains("Betacode"),
        "{text}"
    );
    // Only the terms file reads appended text.
    let other = home.data.join("notes.txt");
    store.write_text(&other, "kept\n").unwrap();
    append(&other, "tail\n");
    assert_eq!(read(&other), "kept\n");
}

// --- IMAP metadata and TLS ---

/// One line, read a byte at a time so that nothing of a TLS greeting is taken.
fn line(stream: &mut impl Read) -> Option<String> {
    let mut bytes = Vec::new();
    let mut byte = [0];
    while !bytes.ends_with(b"\n") {
        if stream.read(&mut byte).ok()? == 0 {
            return None;
        }
        bytes.push(byte[0]);
    }
    Some(String::from_utf8_lossy(&bytes).trim_end().to_owned())
}

fn tls_config(dir: &std::path::Path) -> Arc<rustls::ServerConfig> {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
    let args = "req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=localhost -keyout server.key -out server.pem";
    let out = Command::new("openssl")
        .current_dir(dir)
        .args(args.split(' '))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let cert = CertificateDer::from_pem_file(dir.join("server.pem")).unwrap();
    let key = PrivateKeyDer::from_pem_file(dir.join("server.key")).unwrap();
    let server = rustls::ServerConfig::builder().with_no_client_auth();
    Arc::new(server.with_single_cert(vec![cert], key).unwrap())
}

/// The reply lines before the tagged `OK`.
fn imap_reply(action: &str) -> String {
    let headers = concat!(
        "Message-ID: <tls-interview@example.com>\r\n",
        "From: Talent <talent@cedarco.example.com>\r\n",
        "Subject: =?utf-8?q?Next_steps=3A_technical_screen?=\r\n",
        "Date: Sat, 24 Oct 2026 10:00:00 +0000\r\n\r\n",
    );
    match action {
        "CAPABILITY" => "* CAPABILITY IMAP4rev1 STARTTLS\r\n".into(),
        "EXAMINE" => "* 1 EXISTS\r\n".into(),
        "SEARCH" => "* SEARCH 1\r\n".into(),
        "FETCH" => format!(
            "* 1 FETCH (BODY[HEADER.FIELDS (MESSAGE-ID FROM SUBJECT DATE)] {{{}}}\r\n{headers})\r\n",
            headers.len()
        ),
        "LOGOUT" => "* BYE\r\n".into(),
        _ => String::new(),
    }
}

/// Answers commands until the client leaves or `stop` is read.
fn serve(stream: &mut (impl Read + Write), stop: &str, seen: &mut Vec<String>) {
    while let Some(request) = line(stream) {
        let (tag, command) = request.split_once(' ').unwrap();
        let action = command
            .split_whitespace()
            .next()
            .unwrap()
            .to_ascii_uppercase();
        if action != "CAPABILITY" {
            seen.push(action.clone());
        }
        let reply = format!("{}{tag} OK done\r\n", imap_reply(&action));
        stream.write_all(reply.as_bytes()).unwrap();
        stream.flush().unwrap();
        if action == stop {
            break;
        }
    }
}

/// A mail server on this machine: plain until `STARTTLS`, then TLS. With no
/// certificate it refuses `STARTTLS`. Returns the commands in both parts.
type Seen = (Vec<String>, Vec<String>);

fn mail_server(tls: Option<Arc<rustls::ServerConfig>>) -> (u16, std::thread::JoinHandle<Seen>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _): (TcpStream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream.write_all(b"* OK synthetic IMAP ready\r\n").unwrap();
        let (mut plain, mut sealed) = (Vec::new(), Vec::new());
        match tls {
            Some(tls) => {
                serve(&mut stream, "STARTTLS", &mut plain);
                let connection = rustls::ServerConnection::new(tls).unwrap();
                let mut secure = rustls::StreamOwned::new(connection, stream);
                serve(&mut secure, "LOGOUT", &mut sealed);
            }
            None => {
                while let Some(request) = line(&mut stream) {
                    let (tag, command) = request.split_once(' ').unwrap();
                    let action = command
                        .split_whitespace()
                        .next()
                        .unwrap()
                        .to_ascii_uppercase();
                    let answer = if action == "CAPABILITY" {
                        format!("{}{tag} OK done\r\n", imap_reply(&action))
                    } else {
                        format!("{tag} NO not here\r\n")
                    };
                    plain.push(action);
                    let _ = stream.write_all(answer.as_bytes());
                }
            }
        }
        (plain, sealed)
    });
    (port, server)
}

/// `mail scan` of one IMAP account with the default host and `starttls`.
fn scan(port: u16) -> (Home, port_home::Ran) {
    let accounts = format!(
        "accounts:\n- {{kind: imap, name: bridge, port: {port}, user: 'env:SCAN_USER', password: 'env:SCAN_PASSWORD'}}\n"
    );
    let home = Home::new(&[("mail.yaml", accounts.as_str())]);
    let envs = [
        ("SCAN_USER", "synthetic-user"),
        ("SCAN_PASSWORD", "synthetic-password"),
    ];
    let ran = home.run_with(NOW, &envs, &["mail", "scan"]);
    (home, ran)
}

#[test]
fn the_imap_read_starts_tls_before_it_signs_in_and_signs_out() {
    let certs = tempfile::tempdir().unwrap();
    let (port, server) = mail_server(Some(tls_config(certs.path())));
    let (home, (code, out, err)) = scan(port);
    assert_eq!(code, 0, "{out}{err}");
    let (plain, sealed) = server.join().unwrap();
    assert_eq!(plain, ["STARTTLS"]);
    assert_eq!(sealed, ["LOGIN", "EXAMINE", "SEARCH", "FETCH", "LOGOUT"]);
    let saved = home.read("jobs/inbox.jsonl");
    assert!(saved.contains("Next steps: technical screen"), "{saved}");
}

#[test]
fn a_mail_server_that_refuses_starttls_gets_no_password() {
    let (port, server) = mail_server(None);
    let (_home, (_, out, err)) = scan(port);
    let (plain, _) = server.join().unwrap();
    assert!(plain.contains(&"STARTTLS".to_owned()), "{plain:?}");
    assert!(!plain.contains(&"LOGIN".to_owned()), "{plain:?}");
    assert!(!format!("{out}{err}").contains("synthetic-password"));
}
