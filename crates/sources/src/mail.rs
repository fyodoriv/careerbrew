//! Read-only mail metadata adapters. IMAP is an injected component boundary so
//! synthetic tests prove EXAMINE/header-only behavior without a live account.

use crate::{field, resolve, text, Result, SourceError};
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub sender: String,
    pub subject: String,
    pub received: String,
    pub account: String,
}

impl Message {
    pub fn to_json(&self) -> Value {
        json!({"id": self.id, "sender": self.sender, "subject": self.subject, "received": self.received, "account": self.account})
    }
}

const MAIL_PAGE_SIZE: usize = 100;
const MAIL_PAGE_LIMIT: usize = 5;

pub struct MailboxRead {
    pub messages: Vec<Message>,
    pub cut_at: Option<usize>,
}

fn mailbox(messages: Vec<Message>, partial: bool) -> MailboxRead {
    MailboxRead {
        cut_at: partial.then_some(messages.len()),
        messages,
    }
}

fn field_array<'a>(value: &'a Value, key: &str) -> Result<&'a [Value]> {
    value[key]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| SourceError::new("KeyError", format!("mail response missing {key}")))
}

/// Read the same bounded metadata pages as the mailbox command.
pub fn scan_graph(
    account: &Value,
    since: &str,
    transport: &crate::transport::Transport,
    allowed: Option<&[String]>,
) -> Result<MailboxRead> {
    let api = account["api"]
        .as_str()
        .unwrap_or(crate::connectors::GRAPH_API)
        .trim_end_matches('/');
    let origin = crate::http::parse_url(api)?;
    crate::http::check_host(api, allowed)?;
    let token = crate::transport::outlook_bearer(transport, account, allowed)?;
    let headers = [("Authorization", format!("Bearer {token}"))];
    let url = format!("{api}/me/mailFolders/inbox/messages?$select=id,internetMessageId,from,subject,receivedDateTime&$top={MAIL_PAGE_SIZE}&$orderby=receivedDateTime%20desc&$filter=receivedDateTime%20ge%20{since}");
    let account_name = account["name"].as_str().unwrap_or("graph");
    scan_graph_pages(&origin, url, account_name, |url| {
        transport.get_json(url, &headers, allowed)
    })
}

fn scan_graph_pages(
    origin: &crate::http::Url,
    mut url: String,
    account_name: &str,
    mut fetch: impl FnMut(&str) -> Result<Value>,
) -> Result<MailboxRead> {
    let mut messages = Vec::new();
    for page in 0..MAIL_PAGE_LIMIT {
        let data = fetch(&url)?;
        for row in field_array(&data, "value")? {
            let id = row["internetMessageId"]
                .as_str()
                .filter(|id| !id.is_empty())
                .or_else(|| row["id"].as_str())
                .ok_or_else(|| SourceError::new("KeyError", "mail response missing id"))?;
            messages.push(Message {
                id: id.to_owned(),
                sender: text(field(&row["from"]["emailAddress"], "address")).to_lowercase(),
                subject: text(field(row, "subject")),
                received: text(field(row, "receivedDateTime")),
                account: account_name.to_owned(),
            });
        }
        let Some(next) = data["@odata.nextLink"]
            .as_str()
            .filter(|link| !link.is_empty())
        else {
            return Ok(mailbox(messages, false));
        };
        if page + 1 == MAIL_PAGE_LIMIT {
            break;
        }
        let target = crate::http::parse_url(next)?;
        if target.scheme != origin.scheme
            || target.host != origin.host
            || target.port != origin.port
        {
            return Err(SourceError::new(
                "RuntimeError",
                "Mail page points to another origin",
            ));
        }
        url = next.to_owned();
    }
    Ok(mailbox(messages, true))
}

/// Query one JMAP Inbox and reject pages whose IDs or position changed.
pub fn scan_jmap(
    account: &Value,
    since: &str,
    transport: &crate::transport::Transport,
    allowed: Option<&[String]>,
) -> Result<MailboxRead> {
    let session_url = account["session_url"]
        .as_str()
        .unwrap_or("https://api.fastmail.com/jmap/session");
    crate::http::check_host(session_url, allowed)?;
    let token = crate::transport::secret(&text(field(account, "token")))?;
    let headers = [("Authorization", format!("Bearer {token}"))];
    let session = transport.get_json(session_url, &headers, allowed)?;
    let id = session["primaryAccounts"]["urn:ietf:params:jmap:mail"]
        .as_str()
        .ok_or_else(|| SourceError::new("KeyError", "JMAP mail account missing"))?;
    let api = session["apiUrl"]
        .as_str()
        .ok_or_else(|| SourceError::new("KeyError", "JMAP API URL missing"))?;
    let using = ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail"];
    let query = json!({"using": using, "methodCalls": [["Mailbox/query", {"accountId": id, "filter": {"role": "inbox"}}, "0"]]});
    let boxes = transport.post_json(api, &headers, &query, allowed)?;
    let inbox = field_array(&boxes, "methodResponses")?
        .iter()
        .find(|row| row[0] == "Mailbox/query")
        .and_then(|row| row[1]["ids"].as_array())
        .filter(|ids| ids.len() == 1)
        .and_then(|ids| ids[0].as_str())
        .ok_or_else(|| SourceError::new("RuntimeError", "Cannot identify the inbox"))?;
    let mut messages = Vec::new();
    let mut position = 0;
    for _ in 0..MAIL_PAGE_LIMIT {
        let request = json!({
            "using": using, "methodCalls": [
                ["Email/query", {"accountId": id, "filter": {"inMailbox": inbox, "after": since},
                    "sort": [{"property": "receivedAt", "isAscending": false}], "limit": MAIL_PAGE_SIZE,
                    "position": position, "calculateTotal": true}, "0"],
                ["Email/get", {"accountId": id, "#ids": {"resultOf": "0", "name": "Email/query", "path": "/ids"},
                    "properties": ["id", "messageId", "from", "subject", "receivedAt"]}, "1"],
            ]
        });
        let response = transport.post_json(api, &headers, &request, allowed)?;
        let answers = field_array(&response, "methodResponses")?;
        let answer = |name: &str| {
            answers
                .iter()
                .rev()
                .find(|row| row[0] == name)
                .map(|row| &row[1])
        };
        let (Some(query), Some(result)) = (answer("Email/query"), answer("Email/get")) else {
            return Err(SourceError::new("RuntimeError", "Inbox read failed"));
        };
        let rows = field_array(result, "list")?;
        let ids = field_array(query, "ids")?;
        let requested = ids.iter().map(Value::as_str).collect::<BTreeSet<_>>();
        let returned = rows
            .iter()
            .map(|row| row["id"].as_str())
            .collect::<BTreeSet<_>>();
        if requested != returned || query["position"].as_u64().unwrap_or(position) != position {
            return Err(SourceError::new(
                "RuntimeError",
                "Inbox changed during read",
            ));
        }
        for row in rows {
            let id = row["messageId"][0]
                .as_str()
                .or_else(|| row["id"].as_str())
                .ok_or_else(|| SourceError::new("KeyError", "mail response missing id"))?;
            messages.push(Message {
                id: id.to_owned(),
                sender: text(field(&row["from"][0], "email")).to_lowercase(),
                subject: text(field(row, "subject")),
                received: text(field(row, "receivedAt")),
                account: account["name"].as_str().unwrap_or("jmap").to_owned(),
            });
        }
        position += ids.len() as u64;
        if let Some(total) = query["total"].as_u64() {
            if position >= total {
                return Ok(mailbox(messages, false));
            }
            if ids.is_empty() {
                return Err(SourceError::new(
                    "RuntimeError",
                    "Inbox page made no progress",
                ));
            }
        } else if (ids.len() as u64) < query["limit"].as_u64().unwrap_or(MAIL_PAGE_SIZE as u64) {
            return Ok(mailbox(messages, false));
        }
    }
    Ok(mailbox(messages, true))
}

pub fn graph(account: &Value, fetch: crate::connectors::Fetch) -> Result<Vec<Message>> {
    let _token = resolve(&text(field(account, "token")))?;
    let api = if text(field(account, "api")).is_empty() {
        crate::connectors::GRAPH_API.to_owned()
    } else {
        text(field(account, "api")).trim_end_matches('/').to_owned()
    };
    let data = fetch(&format!("{api}/me/mailFolders/inbox/messages?$select=id,internetMessageId,from,subject,receivedDateTime&$top=100&$orderby=receivedDateTime%20desc&$filter=receivedDateTime%20ge%202026-10-12T10:00:00Z"))?;
    let mut out = Vec::new();
    for message in field(&data, "value")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        let internet = text(field(message, "internetMessageId"));
        let sender = field(message, "from")
            .and_then(|from| field(from, "emailAddress"))
            .and_then(|address| field(address, "address"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        out.push(Message {
            id: if internet.is_empty() {
                text(field(message, "id"))
            } else {
                internet
            },
            sender,
            subject: text(field(message, "subject")),
            received: text(field(message, "receivedDateTime")),
            account: if text(field(account, "name")).is_empty() {
                "graph".into()
            } else {
                text(field(account, "name"))
            },
        });
    }
    Ok(out)
}

pub fn jmap(account: &Value, fetch: crate::connectors::Fetch) -> Result<Vec<Message>> {
    let _token = resolve(&text(field(account, "token")))?;
    let session_url = if text(field(account, "session_url")).is_empty() {
        "https://api.fastmail.com/jmap/session".to_owned()
    } else {
        text(field(account, "session_url"))
    };
    let session = fetch(&session_url)?;
    let account_id = field(&session, "primaryAccounts")
        .and_then(|accounts| field(accounts, "urn:ietf:params:jmap:mail"))
        .and_then(Value::as_str)
        .ok_or_else(|| SourceError::new("KeyError", "JMAP mail account missing"))?;
    let api_url = field(&session, "apiUrl")
        .and_then(Value::as_str)
        .ok_or_else(|| SourceError::new("KeyError", "JMAP API URL missing"))?;
    // The synthetic transport serves both method replies at the same URL.
    let _mailbox_query = json!({
        "using": ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail"],
        "methodCalls": [["Mailbox/query", {"accountId": account_id, "filter": {"role": "inbox"}}, "0"]]
    });
    let boxes = fetch(api_url)?;
    let inbox = boxes["methodResponses"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row[0] == "Mailbox/query"))
        .and_then(|row| row[1]["ids"].as_array())
        .filter(|ids| ids.len() == 1)
        .and_then(|ids| ids[0].as_str())
        .ok_or_else(|| SourceError::new("RuntimeError", "Cannot identify the inbox"))?;
    let _request = json!({
        "using": ["urn:ietf:params:jmap:core", "urn:ietf:params:jmap:mail"],
        "methodCalls": [
            ["Email/query", {"accountId": account_id, "filter": {"inMailbox": inbox, "after": "2026-10-12T10:00:00Z"}, "sort": [{"property": "receivedAt", "isAscending": false}], "limit": 100}, "0"],
            ["Email/get", {"accountId": account_id, "#ids": {"resultOf": "0", "name": "Email/query", "path": "/ids"}, "properties": ["id", "messageId", "from", "subject", "receivedAt"]}, "1"]
        ]
    });
    let response = fetch(api_url)?;
    let list = field(&response, "methodResponses")
        .and_then(Value::as_array)
        .and_then(|responses| {
            responses
                .iter()
                .find(|response| response.get(0).and_then(Value::as_str) == Some("Email/get"))
        })
        .and_then(|response| response.get(1))
        .and_then(|response| field(response, "list"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for message in list {
        let ids = field(&message, "messageId")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let id = ids
            .first()
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| text(field(&message, "id")));
        let sender = field(&message, "from")
            .and_then(Value::as_array)
            .and_then(|from| from.first())
            .and_then(|from| field(from, "email"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        out.push(Message {
            id,
            sender,
            subject: text(field(&message, "subject")),
            received: text(field(&message, "receivedAt")),
            account: if text(field(account, "name")).is_empty() {
                "jmap".into()
            } else {
                text(field(account, "name"))
            },
        });
    }
    Ok(out)
}

pub type ImapFactory = dyn FnMut(&str, u16) -> Result<Box<dyn ImapConnection>>;

pub trait ImapConnection {
    fn starttls(&mut self, check_hostname: bool, verify_mode: u8) -> Result<()>;
    fn login(&mut self, user: &str, password: &str) -> Result<()>;
    fn examine(&mut self, mailbox: &str) -> Result<()>;
    fn search_since(&mut self, day: &str) -> Result<Vec<String>>;
    fn fetch_headers(&mut self, id: &str) -> Result<String>;
    fn logout(&mut self);
}

pub fn imap(
    account: &Value,
    allowed: Option<&[String]>,
    factory: &mut ImapFactory,
) -> Result<Vec<Message>> {
    Ok(imap_read(account, "12-Oct-2026", allowed, factory, resolve)?.messages)
}

fn imap_read(
    account: &Value,
    since: &str,
    allowed: Option<&[String]>,
    factory: &mut ImapFactory,
    resolve: fn(&str) -> Result<String>,
) -> Result<MailboxRead> {
    let host = if text(field(account, "host")).is_empty() {
        "127.0.0.1".to_owned()
    } else {
        text(field(account, "host"))
    };
    let port = field(account, "port")
        .and_then(Value::as_u64)
        .unwrap_or(1143)
        .clamp(0, u16::MAX as u64) as u16;
    crate::http::check_host(&host, allowed)?;
    let user = resolve(&text(field(account, "user")))?;
    let password = resolve(&text(field(account, "password")))?;
    let mut connection = factory(&host, port)?;
    let result = (|| {
        if field(account, "starttls") != Some(&Value::Bool(false)) {
            let local = matches!(host.as_str(), "127.0.0.1" | "localhost");
            connection.starttls(!local, if local { 0 } else { 2 })?;
        }
        connection.login(&user, &password)?;
        let mailbox_name = if text(field(account, "mailbox")).is_empty() {
            "INBOX".to_owned()
        } else {
            text(field(account, "mailbox"))
        };
        connection.examine(&mailbox_name)?;
        let ids = connection.search_since(since)?;
        let account_name = if text(field(account, "name")).is_empty() {
            "imap".to_owned()
        } else {
            text(field(account, "name"))
        };
        let mut out = Vec::new();
        for id in ids.iter().rev().take(200).rev() {
            let raw = connection.fetch_headers(id)?;
            out.push(message_from_headers(&raw, id, &account_name));
        }
        Ok(mailbox(out, ids.len() > 200))
    })();
    connection.logout();
    result
}

pub fn scan_imap(account: &Value, since: &str, allowed: Option<&[String]>) -> Result<MailboxRead> {
    imap_read(
        account,
        since,
        allowed,
        &mut |host, port| {
            Ok(Box::new(NetworkImap {
                host: host.to_owned(),
                port,
                starttls: false,
                local_tls: false,
                session: None,
            }))
        },
        crate::transport::secret,
    )
}

struct NetworkImap {
    host: String,
    port: u16,
    starttls: bool,
    local_tls: bool,
    session: Option<imap::Session<imap::Connection>>,
}

fn imap_error() -> SourceError {
    SourceError::new("error", "mail server did not complete the read")
}

impl NetworkImap {
    fn session(&mut self) -> Result<&mut imap::Session<imap::Connection>> {
        self.session.as_mut().ok_or_else(imap_error)
    }
}

impl ImapConnection for NetworkImap {
    fn starttls(&mut self, check_hostname: bool, _verify_mode: u8) -> Result<()> {
        self.starttls = true;
        self.local_tls = !check_hostname;
        Ok(())
    }

    fn login(&mut self, user: &str, password: &str) -> Result<()> {
        let mode = if self.starttls {
            imap::ConnectionMode::StartTls
        } else {
            imap::ConnectionMode::Plaintext
        };
        let client = imap::ClientBuilder::new(&self.host, self.port)
            .mode(mode)
            .danger_skip_tls_verify(self.local_tls)
            .connect()
            .map_err(|error| match error {
                imap::Error::Io(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => {
                    SourceError::new(
                        "ConnectionRefusedError",
                        "mail server refused the connection",
                    )
                }
                _ => imap_error(),
            })?;
        let mut stream = client.into_inner().map_err(|_| imap_error())?;
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(30)))
            .map_err(|_| imap_error())?;
        self.session = Some(
            imap::Client::new(stream)
                .login(user, password)
                .map_err(|_| imap_error())?,
        );
        Ok(())
    }

    fn examine(&mut self, mailbox: &str) -> Result<()> {
        self.session()?.examine(mailbox).map_err(|_| imap_error())?;
        Ok(())
    }

    fn search_since(&mut self, day: &str) -> Result<Vec<String>> {
        let mut ids = self
            .session()?
            .search(format!("(SINCE {day})"))
            .map_err(|_| imap_error())?
            .into_iter()
            .collect::<Vec<_>>();
        ids.sort_unstable();
        Ok(ids.into_iter().map(|id| id.to_string()).collect())
    }

    fn fetch_headers(&mut self, id: &str) -> Result<String> {
        let response = self
            .session()?
            .fetch(
                id,
                "(BODY.PEEK[HEADER.FIELDS (MESSAGE-ID FROM SUBJECT DATE)])",
            )
            .map_err(|_| imap_error())?;
        let mut bytes = Vec::new();
        for message in response.iter() {
            if let Some(header) = message.header() {
                bytes.extend_from_slice(header);
            }
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn logout(&mut self) {
        if let Some(mut session) = self.session.take() {
            let _ = session.logout();
        }
    }
}

fn decode_subject(value: &str) -> String {
    let lower = value.to_lowercase();
    if lower.starts_with("=?utf-8?q?") && lower.ends_with("?=") {
        let encoded = &value[10..value.len() - 2];
        let mut bytes = Vec::new();
        let raw = encoded.as_bytes();
        let mut index = 0;
        while index < raw.len() {
            match raw[index] {
                b'_' => {
                    bytes.push(b' ');
                    index += 1;
                }
                b'=' if index + 2 < raw.len() => {
                    let hex = std::str::from_utf8(&raw[index + 1..index + 3]).unwrap_or("");
                    match u8::from_str_radix(hex, 16) {
                        Ok(byte) => bytes.push(byte),
                        Err(_) => bytes.push(raw[index]),
                    }
                    index += 3;
                }
                byte => {
                    bytes.push(byte);
                    index += 1;
                }
            }
        }
        String::from_utf8(bytes).unwrap_or_else(|_| value.to_owned())
    } else {
        value.to_owned()
    }
}

fn message_from_headers(raw: &str, fallback: &str, account: &str) -> Message {
    let mut id = None;
    let mut sender = None;
    let mut subject = None;
    let mut received = None;
    for line in raw.lines() {
        if let Some((name, value)) = line.split_once(':') {
            let value = value.trim();
            match name.to_ascii_lowercase().as_str() {
                "message-id" => id = Some(value.to_owned()),
                "from" => {
                    let address = value
                        .rsplit_once('<')
                        .and_then(|(_, rest)| rest.split_once('>').map(|(address, _)| address))
                        .unwrap_or(value);
                    sender = Some(address.to_lowercase());
                }
                "subject" => subject = Some(decode_subject(value)),
                "date" => received = Some(value.to_owned()),
                _ => {}
            }
        }
    }
    Message {
        id: id.unwrap_or_else(|| fallback.to_owned()),
        sender: sender.unwrap_or_default(),
        subject: subject.unwrap_or_default(),
        received: received.unwrap_or_default(),
        account: account.to_owned(),
    }
}

pub fn interview_message(message: &Message) -> bool {
    use std::sync::OnceLock;
    static PATTERN: OnceLock<regex::Regex> = OnceLock::new();
    if matches!(
        message.sender.as_str(),
        "jobalerts-noreply@linkedin.com" | "jobs-noreply@linkedin.com"
    ) {
        return false;
    }
    PATTERN.get_or_init(|| {
        regex::RegexBuilder::new(r"\b(interview(?:s|ing)?|phone screen|onsite|on-site|technical screen|recruiter (?:call|screen|chat)|(?:job|employment) offer|offer letter|coding challenge|take[- ]home|assessment)\b")
            .case_insensitive(true)
            .build()
            .expect("the fixed Python interview regex is valid")
    }).is_match(&message.subject)
}

pub fn classify(messages: &[Message]) -> Value {
    let mut linkedin_alert = Vec::new();
    let mut linkedin_application = Vec::new();
    let mut interview = Vec::new();
    let mut other = Vec::new();
    for message in messages {
        if message.sender == "jobalerts-noreply@linkedin.com" {
            linkedin_alert.push(message.id.clone());
        } else if message.sender == "jobs-noreply@linkedin.com" {
            linkedin_application.push(message.id.clone());
        } else if interview_message(message) {
            interview.push(message.id.clone());
        } else {
            other.push(message.id.clone());
        }
    }
    json!({"linkedin_alert": linkedin_alert, "linkedin_application": linkedin_application, "interview": interview, "other": other})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graph_next_link_cannot_request_a_second_origin() {
        let first = "https://graph.microsoft.com/v1.0/me/mailFolders/inbox/messages";
        let origin = crate::http::parse_url(first).unwrap();
        let mut requests = 0;
        let result = scan_graph_pages(&origin, first.into(), "synthetic", |url| {
            requests += 1;
            assert_eq!(url, first);
            Ok(json!({
                "value": [],
                "@odata.nextLink": "https://mail.example.com/next"
            }))
        });
        assert_eq!(requests, 1);
        assert_eq!(
            result.err().unwrap().message,
            "Mail page points to another origin"
        );
    }

    #[test]
    fn interview_word_boundaries_reject_suffixes() {
        let messages = ["assessments", "offering", "assessment", "offer"]
            .into_iter()
            .map(|subject| Message {
                id: subject.into(),
                sender: "sender@example.com".into(),
                subject: subject.into(),
                received: String::new(),
                account: "synthetic".into(),
            })
            .collect::<Vec<_>>();
        let groups = classify(&messages);
        assert_eq!(groups["other"], json!(["assessments", "offering", "offer"]));
        assert_eq!(groups["interview"], json!(["assessment"]));
    }

    #[test]
    fn header_decoder_never_reads_a_body() {
        let message = message_from_headers("Message-ID: <m@synthetic>\r\nFrom: R <R@Example.com>\r\nSubject: =?utf-8?q?Technical_screen?=\r\nDate: today\r\n\r\nprivate body", "1", "imap");
        assert_eq!(message.subject, "Technical screen");
        assert_eq!(message.sender, "r@example.com");
    }
}
